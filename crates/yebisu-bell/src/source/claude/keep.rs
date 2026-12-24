//! One question from the moment it is shown until it is over. A single task
//! owns it, so its events leave in order and it is answered at most once.

use super::{
    Answering, Place, Shared,
    book::{News, Page},
    connection::{Client, Sent},
    presence::Hidden,
    status::Status,
    transcript::By,
    watch::{View, Wanted, Watch},
};
use crate::{
    hook::{
        self,
        wire::{Left, Note, Order},
    },
    source::{Channel, Episode, HandOff, SourceEvent, SourceName},
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    sync::{OwnedSemaphorePermit, oneshot},
    time::{Instant, sleep, sleep_until, timeout_at},
};
use yebisu_bell_core::{
    ask::Ask,
    desk::{Closed, HandOver},
};

const SOURCE: SourceName = SourceName::ClaudeHook;
/// A client prints within milliseconds. One that says nothing for this long is
/// stopped or stuck, and nobody can know what it still does.
const DELIVERY: Duration = Duration::from_secs(8);
/// How long the agent is watched for what it did with a printed answer. Its
/// records reached the disk within 210 ms of it (measured with 2.1.358).
const PROOF: Duration = Duration::from_secs(5);
const PROOF_LOOK: Duration = Duration::from_millis(25);
/// If the terminal had been faster, the disk would show it by then, unless the
/// command it allowed still runs. That one was allowed by the answer as well.
const NO_OBJECTION: Duration = Duration::from_millis(400);
/// How long an answered agent is watched for its next sign of life.
const RESUME: Duration = Duration::from_secs(600);
const RESUME_LOOK: Duration = Duration::from_millis(100);
const RESUME_FAST_LOOKS: u32 = 100;
/// The origin expires its questions itself; this only catches a lost one.
const GRACE_MS: u64 = 30_000;
/// How often a subagent's waiting hook hears that somebody still cares, and
/// its terminal is asked whether somebody came back.
const PULSE: Duration = Duration::from_secs(1);

pub(super) struct Kept {
    pub episode: Episode,
    pub place: Option<Place>,
    pub folder: Option<PathBuf>,
    pub ask: Ask,
    pub page: Page,
    pub watch: Watch,
    pub seen_mono_ms: u64,
}

/// The parts that outlive the announcement.
struct Open {
    shared: Arc<Shared>,
    episode: Episode,
    /// Given up with the question.
    place: Option<Place>,
    folder: Option<PathBuf>,
    page: Page,
    watch: Watch,
    until: Instant,
    /// The agent was seen going on after an answer.
    moved: bool,
}

/// How waiting for an answer ended.
enum End {
    /// Without a device.
    Closed(Closed),
    /// The origin closed the question.
    Dropped,
    /// Somebody is at the terminal and must see the dialog.
    Present,
    Answer(HandOff),
}

impl Open {
    /// Tells the origin. `None` when there is no origin any more.
    async fn announce(shared: Arc<Shared>, kept: Kept, channel: Channel) -> Option<Self> {
        // A question may not outlive the process that waits for its answer.
        let longest = super::HOOK_TIMEOUT_S * 1_000 - 2 * GRACE_MS;
        let lifetime_ms = shared.context.lifetime_ms.min(longest);
        let asked = SourceEvent::Asked {
            source: SOURCE,
            episode: kept.episode,
            agent: kept.place.as_ref().map(|place| place.key.clone()),
            ask: Box::new(kept.ask),
            channel,
            seen_mono_ms: kept.seen_mono_ms,
            lifetime_ms,
        };
        shared.context.events.send(asked).await.ok()?;
        if let Some(folder) = kept.folder.clone() {
            let works_in = SourceEvent::Folder {
                source: SOURCE,
                episode: kept.episode,
                folder,
            };
            shared.context.events.send(works_in).await.ok()?;
        }
        Some(Self {
            episode: kept.episode,
            place: kept.place,
            folder: kept.folder,
            page: kept.page,
            watch: kept.watch,
            until: Instant::now() + Duration::from_millis(lifetime_ms + GRACE_MS),
            moved: false,
            shared,
        })
    }

    async fn ended(&self, how: Closed) {
        let ended = SourceEvent::Ended {
            source: SOURCE,
            episode: self.episode,
            how,
        };
        let _ = self.shared.context.events.send(ended).await;
    }

    /// Waits until the agent shows that nobody is being asked any more.
    async fn over(&mut self) -> Closed {
        loop {
            tokio::select! {
                biased;
                news = self.page.news.recv() => match news {
                    Some(News::Ran | News::TurnOver) => return Closed::AnsweredAtTerminal,
                    Some(News::SessionOver) | None => return Closed::Withdrawn,
                    Some(News::Look) => {}
                },
                () = sleep(self.watch.pause()) => {}
                () = sleep_until(self.until) => return Closed::Expired,
            }
            let mut view = self.watch.look().await;
            if !view.seen.settled() && self.watch.closed(&view) {
                // Twice, because a dialog may just be making room for the next.
                sleep(RESUME_LOOK).await;
                view = self.watch.look().await;
            }
            if self.watch.closed(&view) {
                return Closed::AnsweredAtTerminal;
            }
        }
    }

    /// Hands `line` over and finds out what the agent did with it.
    async fn give(&mut self, client: &mut Client, line: String, wanted: Wanted) -> HandOver {
        // The last look before the answer leaves: is it already too late?
        while let Ok(news) = self.page.news.try_recv() {
            if news != News::Look {
                return HandOver::Lost;
            }
        }
        let before = self.watch.look().await;
        if self.watch.closed(&before) {
            return HandOver::Lost;
        }
        let printed = deliver(client, line).await;
        if printed != HandOver::Applied {
            return printed;
        }
        self.prove(&before, wanted).await
    }

    /// Finds out what the agent did with a printed answer. That it was printed
    /// proves nothing: the agent keeps the pipe open when the terminal was
    /// faster. `before` is the last look before the answer left.
    async fn prove(&mut self, before: &View, wanted: Wanted) -> HandOver {
        let printed = Instant::now();
        // The call runs, which fits the answer or does not.
        let mut fits = None;
        while printed.elapsed() < PROOF {
            let view = self.watch.look().await;
            // Equal calls: any decision that no other question accounts for.
            let new = |call: &&String| !before.hooked.contains(call);
            let ours = view
                .hooked
                .iter()
                .find(new)
                .is_some_and(|call| self.shared.book.claim(call));
            match view.seen.by {
                Some(By::Hook) => return HandOver::Applied,
                Some(By::Other) => return HandOver::Lost,
                None if ours => return HandOver::Applied,
                None => {}
            }
            let mut runs = view.seen.started;
            while let Ok(news) = self.page.news.try_recv() {
                runs |= news == News::Ran;
                self.moved |= matches!(news, News::Ran | News::TurnOver);
            }
            self.moved |= runs;
            if runs {
                fits = wanted.ran();
            }
            // Calls without a record of their start: either the last dialog
            // closed when the answer arrived and the agent works, or there was
            // no dialog, so nobody else could have answered.
            let went_on = match before.status {
                Some(Status::Waiting) => view.status == Some(Status::Busy),
                _ => self.watch.is_hidden(),
            };
            if went_on && wanted == Wanted::Run {
                fits = fits.or(Some(true));
            }
            match fits {
                Some(false) => return HandOver::Lost,
                // The name of whoever decided follows the end of a short call.
                Some(true) if printed.elapsed() >= NO_OBJECTION => return HandOver::Applied,
                _ => sleep(PROOF_LOOK).await,
            }
        }
        HandOver::Unknown
    }

    /// Waits for the first sign that the agent works again.
    async fn resumed(&mut self) -> bool {
        let until = Instant::now() + RESUME;
        let mut looks = 0;
        loop {
            if self.moved || self.watch.look().await.status == Some(Status::Busy) {
                return true;
            }
            looks += 1;
            let pause = if looks < RESUME_FAST_LOOKS {
                RESUME_LOOK
            } else {
                self.watch.pause()
            };
            tokio::select! {
                biased;
                news = self.page.news.recv() => match news {
                    Some(News::Ran | News::TurnOver) => return true,
                    Some(News::SessionOver) | None => return false,
                    Some(News::Look) => {}
                },
                () = sleep(pause) => {}
                () = sleep_until(until) => return false,
            }
        }
    }
}

/// A question whose client waits for the answer. `hidden` is set when the
/// dialog is not drawn for as long as the client waits.
pub(super) async fn held(
    shared: Arc<Shared>,
    mut kept: Kept,
    mut client: Client,
    held: OwnedSemaphorePermit,
    answering: Answering,
    hidden: Option<Hidden>,
) {
    kept.watch.hide(hidden.is_some());
    let again = hidden.is_some().then(|| kept.ask.clone());
    let seen_mono_ms = kept.seen_mono_ms;
    let (channel, mut answer) = oneshot::channel::<HandOff>();
    let Some(mut open) = Open::announce(shared, kept, Channel::Once(channel)).await else {
        return;
    };
    let end = tokio::select! {
        // The end of a question before an answer to it.
        biased;
        end = attend(&mut client, hidden) => end,
        how = open.over() => End::Closed(how),
        taken = &mut answer => taken.map_or(End::Dropped, End::Answer),
    };
    if !matches!(end, End::Answer(_)) {
        // Whatever is on its way comes too late.
        answer.close();
        if let Ok(late) = answer.try_recv() {
            let _ = late.done.send(HandOver::Lost);
        }
    }
    match end {
        End::Dropped => {
            client.order(&Order::Release).await;
        }
        End::Closed(how) => {
            client.order(&Order::Release).await;
            open.ended(how).await;
        }
        End::Present => {
            client.order(&Order::Release).await;
            drop((client, held));
            open.ended(Closed::Withdrawn).await;
            if let Some(ask) = again {
                hand_to_terminal(open, ask, seen_mono_ms).await;
            }
        }
        End::Answer(HandOff { commit, done }) => {
            let line = answering(&commit).filter(|line| hook::is_decision(line));
            let result = match line.and_then(|line| Some((Wanted::of(&line)?, line))) {
                Some((wanted, line)) => open.give(&mut client, line, wanted).await,
                // The agent never got it, and the dialog is still open. There
                // is no outcome of its own for that; unknown makes a person look.
                None => HandOver::Unknown,
            };
            if result == HandOver::Applied {
                open.page.answered();
            } else {
                client.order(&Order::Release).await;
            }
            let _ = done.send(result);
            drop((client, held));
            if result == HandOver::Applied {
                follow(open).await;
            }
        }
    }
}

/// The same question again, now that its dialog is on the terminal: it is a
/// new episode, because it can no longer be answered from a device.
async fn hand_to_terminal(mut open: Open, ask: Ask, seen_mono_ms: u64) {
    let shared = open.shared.clone();
    open.watch.hide(false);
    let kept = Kept {
        episode: shared.episode(),
        place: open.place,
        folder: open.folder,
        ask,
        page: open.page,
        watch: open.watch,
        seen_mono_ms,
    };
    terminal_only(shared, kept).await;
}

/// Reports when an answered agent goes on.
async fn follow(mut open: Open) {
    // The next question of this terminal is not this one.
    open.place = None;
    let Ok(_place) = open.shared.watched.clone().try_acquire_owned() else {
        return;
    };
    if open.resumed().await {
        let resumed = SourceEvent::Resumed {
            source: SOURCE,
            episode: open.episode,
        };
        let _ = open.shared.context.events.send(resumed).await;
    }
}

/// A question that only its terminal can answer: no client waits.
pub(super) async fn terminal_only(shared: Arc<Shared>, kept: Kept) {
    // Beyond this many the terminal and Herdr's own state still show it.
    let Ok(_place) = shared.watched.clone().try_acquire_owned() else {
        return;
    };
    let Some(mut open) = Open::announce(shared, kept, Channel::TerminalOnly).await else {
        return;
    };
    let how = open.over().await;
    open.ended(how).await;
}

/// Waits until the client leaves by itself, or has to because its dialog is
/// hidden and somebody came back.
async fn attend(client: &mut Client, hidden: Option<Hidden>) -> End {
    let Some(hidden) = hidden else {
        return End::Closed(left(client).await);
    };
    loop {
        tokio::select! {
            biased;
            how = left(client) => return End::Closed(how),
            () = sleep(PULSE) => {}
        }
        if hidden.is_over() {
            return End::Present;
        }
        // The client leaves by itself when these stop coming.
        if client.order(&Order::Hold).await != Sent::Whole {
            return End::Closed(Closed::Withdrawn);
        }
    }
}

/// Tells why a client left.
async fn left(client: &mut Client) -> Closed {
    loop {
        match client.note().await {
            Some(Note::Left {
                why: Left::Stopped | Left::OutputClosed,
            }) => return Closed::AnsweredAtTerminal,
            // Killed, or its agent was.
            Some(Note::Left {
                why: Left::ParentGone,
            })
            | None => return Closed::Withdrawn,
            // It has nothing to print yet, so these mean nothing.
            Some(Note::Writing | Note::Written | Note::NotWritten) => {}
        }
    }
}

/// Hands the line over, once. `Applied` means here that it was printed whole.
async fn deliver(client: &mut Client, line: String) -> HandOver {
    match client.order(&Order::Write { line }).await {
        Sent::Whole => {}
        Sent::Gone => return HandOver::Lost,
        Sent::Stuck => return HandOver::Unknown,
    }
    let until = Instant::now() + DELIVERY;
    let mut writing = false;
    loop {
        match timeout_at(until, client.note()).await {
            Ok(Some(Note::Writing)) => writing = true,
            Ok(Some(Note::Written)) => return HandOver::Applied,
            Ok(Some(Note::NotWritten | Note::Left { .. })) => return HandOver::Lost,
            Ok(None) if writing => return HandOver::Unknown,
            Ok(None) => return HandOver::Lost,
            Err(_) => return HandOver::Unknown,
        }
    }
}
