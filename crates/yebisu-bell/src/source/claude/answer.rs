//! The way of one answer to the agent, and what the agent did with it.

use super::{
    book::News,
    connection::{Client, Sent},
    keep::Open,
    status::Status,
    watch::{View, Wanted},
};
use crate::hook::wire::{Note, Order};
use std::time::Duration;
use tokio::time::{Instant, sleep, sleep_until, timeout_at};
use yebisu_bell_core::desk::HandOver;

/// The result must be there before the origin gives up, which is after five
/// seconds. The agent's records of a finished call reached the disk within
/// 210 ms (measured with 2.1.358).
pub(super) const RESULT: Duration = Duration::from_millis(4_500);
const PROOF_LOOK: Duration = Duration::from_millis(25);
/// How long an answered agent is watched for its next sign of life.
const RESUME: Duration = Duration::from_secs(600);
const RESUME_LOOK: Duration = Duration::from_millis(100);
const RESUME_FAST_LOOKS: u32 = 100;

impl Open {
    /// Hands `line` over and finds out what the agent did with it.
    pub(super) async fn give(
        &mut self,
        client: &mut Client,
        line: String,
        wanted: Wanted,
        until: Instant,
    ) -> HandOver {
        // The last look before the answer leaves: is it already too late?
        while let Ok(news) = self.page.news.try_recv() {
            if news != News::Look {
                return HandOver::Lost;
            }
        }
        let before = self.look().await;
        if self.watch.closed(&before) {
            return HandOver::Lost;
        }
        self.page.answered();
        match deliver(client, line, until).await {
            HandOver::Applied => self.prove(&before, wanted, until).await,
            other => other,
        }
    }

    /// Finds out what the agent did with a printed answer. That it was printed
    /// proves nothing: the agent keeps the pipe open when the terminal was
    /// faster. Nor does it help that the call starts or that the agent works
    /// again, because a key can have come first. Who it was is on the disk only
    /// when the call has ended, so the answer to a long one stays unknown.
    /// `before` is the last look before the answer left.
    async fn prove(&mut self, before: &View, wanted: Wanted, until: Instant) -> HandOver {
        loop {
            let view = self.look().await;
            // Of equal calls, any that no other question accounts for.
            let earlier = |id: &str| before.taken(wanted).any(|call| call.id == id);
            let ours = view
                .taken(wanted)
                .find(|call| !earlier(&call.id) && self.page.claim(&call.id));
            if let Some(call) = ours {
                self.moved |= call.seen.started || call.seen.ended;
                return HandOver::Applied;
            }
            if view.named() {
                return HandOver::Lost;
            }
            let mut reported = false;
            while let Ok(news) = self.page.news.try_recv() {
                reported |= news == News::Ran;
                self.moved |= matches!(news, News::Ran | News::TurnOver);
            }
            let runs = reported || view.started();
            self.moved |= runs || self.went_on(before, &view);
            match wanted.ran() {
                Some(false) if runs => return HandOver::Lost,
                // No dialog was drawn: nobody else can have let it run.
                Some(true) if reported && self.watch.is_hidden() => return HandOver::Applied,
                _ => {}
            }
            if view.gone || Instant::now() >= until {
                return HandOver::Unknown;
            }
            sleep(PROOF_LOOK).await;
        }
    }

    /// Whether the last open dialog has closed. Not every call leaves a record
    /// of its start.
    fn went_on(&self, before: &View, now: &View) -> bool {
        !self.watch.is_hidden()
            && before.status == Some(Status::Waiting)
            && now.status == Some(Status::Busy)
    }

    /// Waits for the first sign that the agent works again.
    pub(super) async fn resumed(&mut self) -> bool {
        let until = Instant::now() + RESUME;
        let mut looks = 0;
        while !self.moved {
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
        true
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
