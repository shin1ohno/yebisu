//! One question from the moment it is shown until it is over. A single task
//! owns it, so its events leave in order and it is answered at most once.

use super::{
    Answering, Place, Shared, answer,
    book::{News, Page},
    connection::Client,
    presence::Hidden,
    watch::{View, Wanted, Watch},
};
use crate::{
    clock::SharedClock,
    hook::{
        self,
        wire::{Left, Note, Order},
    },
    source::{AgentKey, Channel, Episode, HandOff, SourceEvent, SourceName},
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    sync::{OwnedSemaphorePermit, oneshot, watch},
    task::spawn_blocking,
    time::{Instant, sleep, sleep_until},
};
use yebisu_bell_core::{
    ask::Ask,
    desk::{Closed, HandOver},
};

const SOURCE: SourceName = SourceName::ClaudeHook;
/// Between two looks that must agree.
const SURE: Duration = Duration::from_millis(100);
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
    /// Somebody has just used the terminal where the dialog is drawn.
    pub attended: bool,
}

/// The parts that outlive the announcement.
pub(super) struct Open {
    shared: Arc<Shared>,
    episode: Episode,
    /// Given up with the question.
    place: Option<Place>,
    folder: Option<PathBuf>,
    pub page: Page,
    pub watch: Watch,
    pub until: Instant,
    /// When the agent was seen going on after an answer, on the monotonic clock.
    pub moved: Option<u64>,
    /// What an answer wanted, and the last look before it left, while the agent
    /// has not said who allowed the call that it has started.
    pub given: Option<(View, Wanted)>,
}

/// How waiting for an answer ended.
enum End {
    /// Without a device.
    Closed(Closed),
    /// The origin closed the question.
    Dropped,
    /// The dialog that waiting has hidden is drawn, or must be.
    Shown,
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
            attended: kept.attended,
            // What a subagent asks again is asked at its terminal, where somebody
            // is; the push side knows such a one without a word.
            repeats: None,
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
            moved: None,
            given: None,
            shared,
        })
    }

    pub(super) fn clock(&self) -> &SharedClock {
        &self.shared.context.clock
    }

    async fn ended(&self, how: Closed) {
        let ended = SourceEvent::Ended {
            source: SOURCE,
            episode: self.episode,
            how,
        };
        let _ = self.shared.context.events.send(ended).await;
    }

    /// Looks at everything outside the hook, and learns which call it is.
    pub(super) async fn look(&mut self) -> View {
        let view = self.watch.look(self.page.others()).await;
        self.page.can_be(&view.calls, view.sure);
        view
    }

    /// Whether `view` shows that nobody is being asked this question any more.
    pub(super) fn is_over(&self, view: &View) -> bool {
        self.watch.closed(view) || self.page.takes(view.settled_ones())
    }

    /// Waits until the agent shows that nobody is being asked any more, or is
    /// no longer there itself.
    async fn over(&mut self) -> Closed {
        let mut moves = self.place.as_ref().and_then(|place| place.moves.clone());
        loop {
            tokio::select! {
                biased;
                news = self.page.news.recv() => match news {
                    Some(News::Ran | News::TurnOver) => return Closed::AnsweredAtTerminal,
                    Some(News::SessionOver) | None => return Closed::Withdrawn,
                    Some(News::Look) => {}
                },
                agent = moved(&mut moves) => {
                    let moved = SourceEvent::Moved {
                        source: SOURCE,
                        episode: self.episode,
                        agent,
                    };
                    let _ = self.shared.context.events.send(moved).await;
                    continue;
                }
                () = sleep(self.watch.pause()) => {}
                () = sleep_until(self.until) => return Closed::Expired,
            }
            let mut view = self.look().await;
            if !view.settled() && self.watch.closed(&view) {
                // Twice, because a dialog may just be making room for the next.
                sleep(SURE).await;
                view = self.look().await;
            }
            if self.is_over(&view) {
                return Closed::AnsweredAtTerminal;
            }
            if view.gone {
                return Closed::Withdrawn;
            }
        }
    }
}

/// The next name of a terminal; never, when it cannot have another one.
async fn moved(moves: &mut Option<watch::Receiver<AgentKey>>) -> AgentKey {
    if let Some(moves) = moves
        && moves.changed().await.is_ok()
    {
        return moves.borrow_and_update().clone();
    }
    std::future::pending().await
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
        End::Shown => {
            client.order(&Order::Release).await;
            drop((client, held));
            open.ended(Closed::Withdrawn).await;
            let gone = open.look().await.gone;
            if let Some(ask) = again.filter(|_| !gone) {
                hand_to_terminal(open, ask, seen_mono_ms).await;
            }
        }
        End::Answer(HandOff {
            commit,
            right,
            done,
        }) => {
            let until = Instant::now() + answer::RESULT;
            // It can repeat a question that is megabytes long.
            let line = spawn_blocking(move || {
                let line = answering(&commit).filter(|line| hook::is_decision(line))?;
                Some((Wanted::of(&line)?, line))
            });
            let line = line.await.ok().flatten();
            let wanted = line.as_ref().map(|(wanted, _)| *wanted);
            let result = match line {
                Some((wanted, line)) if right.holds() => {
                    open.give(&mut client, line, wanted, until).await
                }
                // The agent never got it, and the dialog is still open. There
                // is no outcome of its own for that; unknown makes a person look.
                _ => HandOver::Unknown,
            };
            if !matches!(result, HandOver::Applied | HandOver::Started) {
                client.order(&Order::Release).await;
            } else if wanted == Some(Wanted::Refuse) {
                open.page.refused();
            }
            let _ = done.send(result);
            drop((client, held));
            // The agent of an unknown answer can still have been seen going on.
            let goes_on = match result {
                HandOver::Applied | HandOver::Started => true,
                HandOver::Unknown => open.moved.is_some(),
                HandOver::Lost => false,
            };
            if goes_on {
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
        // Coming back is why the dialog is there now.
        attended: true,
    };
    terminal_only(shared, kept).await;
}

/// Reports when an answered agent goes on, and later who allowed a call that
/// outlasted the hand-over.
async fn follow(mut open: Open) {
    // The next question of this terminal is not this one.
    open.place = None;
    let Ok(_place) = open.shared.watched.clone().try_acquire_owned() else {
        return;
    };
    let (source, episode) = (SOURCE, open.episode);
    let events = open.shared.context.events.clone();
    if let Some(seen_mono_ms) = open.resumed().await {
        let resumed = SourceEvent::Resumed {
            source,
            episode,
            seen_mono_ms,
        };
        let _ = events.send(resumed).await;
    }
    if let Some(result) = open.proof().await {
        let proved = SourceEvent::Proved {
            source,
            episode,
            result,
        };
        let _ = events.send(proved).await;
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
        return End::Closed(left(client).await.unwrap_or(Closed::Withdrawn));
    };
    loop {
        tokio::select! {
            biased;
            // Without a word, it has given up on a listener that had no time.
            how = left(client) => return how.map_or(End::Shown, End::Closed),
            () = sleep(PULSE) => {}
        }
        if hidden.is_over().await {
            return End::Shown;
        }
        // It leaves by itself when these stop coming.
        client.order(&Order::Hold).await;
    }
}

/// Tells why a client left; `None` when it did not say.
async fn left(client: &mut Client) -> Option<Closed> {
    loop {
        match client.note().await? {
            Note::Left {
                why: Left::Stopped | Left::OutputClosed,
            } => return Some(Closed::AnsweredAtTerminal),
            Note::Left {
                why: Left::ParentGone,
            } => return Some(Closed::Withdrawn),
            // It has nothing to print yet, so these mean nothing.
            Note::Writing | Note::Written | Note::NotWritten => {}
        }
    }
}
