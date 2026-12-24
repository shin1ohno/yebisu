//! Esc to an agent that has no focus: not twice in a moment, not much later.
use super::{AgentKey, Herdr};
use crate::{Error, Result};
use std::collections::{BTreeMap, VecDeque};

/// Most requests that wait for their link.
pub const ESC_PENDING: usize = 16;
/// Shortest time between two Esc to one agent: a second one right after the
/// first opens another mode in some programs.
const REPEAT_MS: u64 = 500;
/// Longest wait; an older Esc would stop something the person did not mean.
const MAX_AGE_MS: u64 = 5_000;
const QUEUE: &str = "the Esc queue";

/// One Esc a person asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EscRequest {
    /// The agent.
    pub key: AgentKey,
    /// The row's epoch; do not send when the host has another one now.
    pub epoch: String,
    /// When the person asked.
    pub asked_ms: u64,
}

/// What [`EscGuard::take`] hands over; both are in the order of the swipes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EscTurn {
    /// Send these now.
    pub due: Vec<EscRequest>,
    /// Too old to send: tell the person.
    pub expired: Vec<EscRequest>,
}

/// Lets one Esc per agent through in 500 ms, and keeps a few for a busy link.
#[derive(Clone, Debug, Default)]
pub struct EscGuard {
    pending: VecDeque<EscRequest>,
    /// Not sendable any more and not reported yet; at most as many as wait.
    expired: VecDeque<EscRequest>,
    /// The request each agent last got, for the last 500 ms.
    sent: BTreeMap<AgentKey, Sent>,
}

#[derive(Clone, Copy, Debug)]
struct Sent {
    at_ms: u64,
    asked_ms: u64,
}

impl EscGuard {
    /// Queues one Esc. `AlreadySent`: one waits or just left. `Full`: 16 wait.
    pub fn ask(&mut self, key: &AgentKey, epoch: &str, now_ms: u64) -> Result<()> {
        self.sent
            .retain(|_, sent| within(sent.at_ms, now_ms, REPEAT_MS - 1));
        // One for a daemon that is gone would never leave.
        self.expire(|esc| {
            within(esc.asked_ms, now_ms, MAX_AGE_MS) && (esc.key != *key || esc.epoch == epoch)
        });
        if self.sent.contains_key(key) || self.waits(key) {
            return Err(Error::AlreadySent);
        }
        if self.pending.len() >= ESC_PENDING {
            return Err(Error::Full(QUEUE));
        }
        self.pending.push_back(EscRequest {
            key: key.clone(),
            epoch: epoch.to_owned(),
            asked_ms: now_ms,
        });
        Ok(())
    }

    /// Hands over everything that waits. Give back what could not be sent.
    pub fn take(&mut self, now_ms: u64) -> EscTurn {
        self.expire(|esc| within(esc.asked_ms, now_ms, MAX_AGE_MS));
        let due = Vec::from(std::mem::take(&mut self.pending));
        for esc in &due {
            let sent = Sent {
                at_ms: now_ms,
                asked_ms: esc.asked_ms,
            };
            self.sent.insert(esc.key.clone(), sent);
        }
        EscTurn {
            due,
            expired: std::mem::take(&mut self.expired).into(),
        }
    }

    /// Takes back a request whose link was busy; its age goes on.
    // `AlreadySent`: a newer one waits or just left. `Full`: 16 wait.
    pub fn keep(&mut self, request: EscRequest) -> Result<()> {
        let last = self.sent.get(&request.key);
        let newer = last.is_some_and(|sent| sent.asked_ms != request.asked_ms);
        if !newer {
            // It did not leave, so it does not count as sent.
            self.sent.remove(&request.key);
        }
        if newer || self.waits(&request.key) {
            return Err(Error::AlreadySent);
        }
        if self.pending.len() >= ESC_PENDING {
            return Err(Error::Full(QUEUE));
        }
        let at = self
            .pending
            .partition_point(|esc| esc.asked_ms <= request.asked_ms);
        self.pending.insert(at, request);
        Ok(())
    }

    /// Drops what waits for a host that was deleted.
    pub fn forget(&mut self, host: &str, herdr: Herdr) {
        let others = |esc: &EscRequest| esc.key.host != host || esc.key.herdr != herdr;
        self.pending.retain(others);
        self.expired.retain(others);
    }

    /// Moves what `keep` refuses to the ones to report.
    fn expire(&mut self, keep: impl Fn(&EscRequest) -> bool) {
        let (pending, expired) = self.pending.drain(..).partition::<VecDeque<_>, _>(keep);
        self.pending = pending;
        self.expired.extend(expired);
        let extra = self.expired.len().saturating_sub(ESC_PENDING);
        self.expired.drain(..extra);
    }

    fn waits(&self, key: &AgentKey) -> bool {
        self.pending.iter().any(|esc| esc.key == *key)
    }
}

/// Whether `at` is at most `limit` before now. A clock that went back makes
/// every older time too old.
fn within(at: u64, now_ms: u64, limit: u64) -> bool {
    now_ms.checked_sub(at).is_some_and(|age| age <= limit)
}
