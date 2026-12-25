//! Answers that have left for one satellite and whose fate is not known yet.
//! They outlive a connection: when it breaks after an answer has left, the
//! answer may or may not have arrived, and only the satellite knows. A new
//! connection often stands within a second, while the person still waits, so the
//! same envelope is sent once more. That is safe: the satellite decides a press
//! once and tells every copy the same.

use super::AGAIN;
use crate::origin::task::millis;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::oneshot;
use yebisu_bell_core::{answer::Answer, desk::Outcome};

#[derive(Debug, Default)]
pub(super) struct Lane(Mutex<Live>);

#[derive(Debug, Default)]
struct Live {
    /// Numbers of requests and of connections. Neither repeats, so a reply on a
    /// new connection cannot be taken for one to another request.
    last: u64,
    sent: HashMap<u64, Sent>,
}

#[derive(Debug)]
struct Sent {
    answer: Box<Answer>,
    reply: oneshot::Sender<Outcome>,
    since_ms: u64,
    /// The connection it went over last.
    over: u64,
    again: bool,
}

impl Lane {
    fn lock(&self) -> MutexGuard<'_, Live> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A number that was never used here.
    pub(super) fn number(&self) -> u64 {
        let mut live = self.lock();
        live.last += 1;
        live.last
    }

    /// Notes an answer right before it leaves over connection `over`.
    pub(super) fn leaves(
        &self,
        id: u64,
        answer: Box<Answer>,
        reply: oneshot::Sender<Outcome>,
        over: u64,
        now_ms: u64,
    ) {
        let sent = Sent {
            answer,
            reply,
            since_ms: now_ms,
            over,
            again: false,
        };
        let mut live = self.lock();
        // Nobody waits for these any more.
        live.sent.retain(|_, sent| !sent.reply.is_closed());
        live.sent.insert(id, sent);
    }

    /// What the satellite decided.
    pub(super) fn decided(&self, id: u64, outcome: Outcome) {
        let Some(sent) = self.lock().sent.remove(&id) else {
            return;
        };
        // "This copy was not applied" says nothing of the one before it.
        let unsure = sent.again && outcome == Outcome::HostUnreachable;
        let outcome = if unsure { Outcome::Unknown } else { outcome };
        let _ = sent.reply.send(outcome);
    }

    /// The answers that go out again over the new connection `over`. Those that
    /// are too old stay with the connection that lost them.
    pub(super) fn again(&self, over: u64, now_ms: u64) -> Vec<(u64, Box<Answer>)> {
        let mut live = self.lock();
        let young = live
            .sent
            .iter_mut()
            .filter(|(_, sent)| now_ms.saturating_sub(sent.since_ms) < millis(AGAIN))
            .map(|(id, sent)| {
                (sent.over, sent.again) = (over, true);
                (*id, sent.answer.clone())
            });
        let mut young: Vec<_> = young.collect();
        young.sort_by_key(|(id, _)| *id);
        young
    }

    /// Connection `over` has ended. When no other one has taken its answers over
    /// in time, whoever waits hears that nothing is known.
    pub(super) fn ended(self: Arc<Self>, over: u64) {
        let left = move |sent: &Sent| sent.over == over;
        if !self.lock().sent.values().any(left) {
            return;
        }
        tokio::spawn(async move {
            tokio::time::sleep(AGAIN).await;
            self.lock().sent.retain(|_, sent| !left(sent));
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
