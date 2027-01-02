//! The way of one answer to the agent, and what the agent did with it.

use super::{
    book::News,
    connection::{Client, Sent},
    keep::Open,
    status::Status,
    transcript::Call,
    watch::{View, Wanted},
};
use crate::{
    hook::wire::{Note, Order},
    source::Right,
};
use std::time::Duration;
use tokio::time::{Instant, sleep, sleep_until, timeout_at};
use yebisu_bell_core::{desk::HandOver, record::Proof};

/// The result must be there before the origin gives up, which is after five
/// seconds. The agent's records of a finished call reached the disk within
/// 210 ms (measured with 2.1.358).
pub(super) const RESULT: Duration = Duration::from_millis(4_500);
const PROOF_LOOK: Duration = Duration::from_millis(25);
/// How long a call that was seen starting may take to end before the device
/// hears that it is under way. A call that ends sooner has its decider named.
const NAMED: Duration = Duration::from_millis(700);
/// How long the agent has for that name once its turn or its session is over.
const LAST_WORDS: Duration = Duration::from_secs(3);
/// Between two looks at a call that runs. Its end is reported, too, so this
/// only makes up for a report that got lost.
const PROOF_PAUSE: Duration = Duration::from_secs(2);
/// How long an answered agent is watched for its next sign of life.
const RESUME: Duration = Duration::from_secs(600);
const RESUME_LOOK: Duration = Duration::from_millis(100);
const RESUME_FAST_LOOKS: u32 = 100;

impl Open {
    /// Hands `line` over, if its device still has the `right` to it, and finds
    /// out what the agent did with it.
    pub(super) async fn give(
        &mut self,
        client: &mut Client,
        (line, wanted): (String, Wanted),
        right: &Right,
        until: Instant,
    ) -> HandOver {
        // The last look before the answer leaves: is it already too late?
        while let Ok(news) = self.page.news.try_recv() {
            if news != News::Look {
                return HandOver::Lost;
            }
        }
        let before = self.look().await;
        if self.is_over(&before) {
            return HandOver::Lost;
        }
        // That look waits for the disk, for as long as the disk likes.
        let Some(act) = right.act() else {
            return HandOver::Unknown;
        };
        self.page.answered();
        let result = match deliver(client, line, until).await {
            HandOver::Applied => {
                let result = self.prove(&before, wanted, until).await;
                self.given = (result == HandOver::Started).then_some((before, wanted));
                result
            }
            other => other,
        };
        // An agent that stands still has the line in its pipe and reads it later.
        if result != HandOver::Unknown {
            act.over();
        }
        result
    }

    /// What the agent itself says about who decided the call.
    fn named(&self, before: &View, view: &View, wanted: Wanted) -> Option<Proof> {
        // Of equal calls, any that no other question accounts for.
        let earlier = |id: &str| before.taken(wanted).any(|call| call.id == id);
        let ours = view
            .taken(wanted)
            .any(|call| !earlier(&call.id) && self.page.claim(&call.id));
        if ours {
            return Some(Proof::Applied);
        }
        view.named().then_some(Proof::Lost)
    }

    /// The agent was seen going on, now or before.
    fn moves(&mut self, moves: bool) {
        if moves && self.moved.is_none() {
            self.moved = Some(self.clock().mono_ms());
        }
    }

    /// Finds out what the agent did with a printed answer. That it was printed
    /// proves nothing: the agent keeps the pipe open when the terminal was
    /// faster. That the agent works again does not help either, because a key
    /// can have come first. Who it was is on the disk only when the call has
    /// ended. If exactly the allowed call is seen starting and does not end
    /// soon, the answer is `Started`: what the device allowed is under way,
    /// whoever was first. `before` is the last look before the answer left.
    async fn prove(&mut self, before: &View, wanted: Wanted, until: Instant) -> HandOver {
        let mut under_way: Option<Instant> = None;
        loop {
            let view = self.look().await;
            let named = self.named(before, &view, wanted);
            let ran = |call: &Call| call.seen.started || call.seen.ended;
            match named {
                Some(Proof::Applied) => {
                    self.moves(view.taken(wanted).any(ran));
                    return HandOver::Applied;
                }
                Some(Proof::Lost) => return HandOver::Lost,
                None => {}
            }
            let mut reported = false;
            while let Ok(news) = self.page.news.try_recv() {
                reported |= news == News::Ran;
                self.moves(matches!(news, News::Ran | News::TurnOver));
            }
            let runs = reported || view.started();
            self.moves(runs || self.went_on(before, &view));
            match wanted.ran() {
                Some(false) if runs => return HandOver::Lost,
                // No dialog was drawn: nobody else can have let it run.
                Some(true) if reported && self.watch.is_hidden() => return HandOver::Applied,
                _ => {}
            }
            let now = Instant::now();
            match view.started_since(before) {
                // It ran already when the answer left. Only now it is certain
                // that this is the question's call.
                Some(false) => return HandOver::Lost,
                // Only for a call that runs exactly as it was asked about: that
                // one with an answer inside runs does not show which answer.
                Some(true) if wanted == Wanted::Run => {
                    let since = *under_way.get_or_insert(now);
                    if now >= (since + NAMED).min(until) || view.gone {
                        return HandOver::Started;
                    }
                }
                _ => {}
            }
            if view.gone || now >= until {
                return HandOver::Unknown;
            }
            sleep(PROOF_LOOK).await;
        }
    }

    /// Waits until the agent says who allowed the call that it has started.
    /// `None` when it never did.
    pub(super) async fn proof(&mut self) -> Option<Proof> {
        let (before, wanted) = self.given.take()?;
        let mut until = self.until;
        // Right after a report the name can be on its way to the disk.
        let mut soon = Instant::now();
        loop {
            let view = self.look().await;
            let named = self.named(&before, &view, wanted);
            let now = Instant::now();
            if named.is_some() || view.gone || now >= until {
                return named;
            }
            let pause = if now < soon { RESUME_LOOK } else { PROOF_PAUSE };
            tokio::select! {
                biased;
                news = self.page.news.recv() => {
                    soon = Instant::now() + LAST_WORDS;
                    match news? {
                        News::TurnOver | News::SessionOver => until = until.min(soon),
                        News::Ran | News::Look => {}
                    }
                }
                () = sleep_until(until.min(now + pause)) => {}
            }
        }
    }

    /// Whether the last open dialog has closed. Not every call leaves a record
    /// of its start.
    fn went_on(&self, before: &View, now: &View) -> bool {
        !self.watch.is_hidden()
            && before.status == Some(Status::Waiting)
            && now.status == Some(Status::Busy)
    }

    /// Waits for the first sign that the agent works again, and tells when it
    /// was seen.
    pub(super) async fn resumed(&mut self) -> Option<u64> {
        if self.moved.is_none() {
            let moves = self.goes_on().await;
            self.moves(moves);
        }
        self.moved
    }

    async fn goes_on(&mut self) -> bool {
        let until = Instant::now() + RESUME;
        let mut looks = 0;
        loop {
            let view = self.look().await;
            if view.status == Some(Status::Busy) {
                return true;
            }
            if view.gone {
                return false;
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

/// Hands the line over, once. `Applied` means here that it was printed whole. A
/// client prints within milliseconds; one that says nothing until the end is
/// stopped or stuck, and nobody can know what it still does.
async fn deliver(client: &mut Client, line: String, until: Instant) -> HandOver {
    match client.order(&Order::Write { line }).await {
        Sent::Whole => {}
        Sent::Gone => return HandOver::Lost,
        Sent::Stuck => return HandOver::Unknown,
    }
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
