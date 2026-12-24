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
    /// When each agent last got one, for the last 500 ms.
    sent: BTreeMap<AgentKey, u64>,
}

impl EscGuard {
    /// Queues one Esc. `AlreadySent`: one waits or just left. `Full`: 16 wait.
    pub fn ask(&mut self, key: &AgentKey, epoch: &str, now_ms: u64) -> Result<()> {
        self.sent.retain(|_, at| within(*at, now_ms, REPEAT_MS - 1));
        self.pending
            .retain(|esc| within(esc.asked_ms, now_ms, MAX_AGE_MS));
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
        let (due, expired): (Vec<_>, Vec<_>) = self
            .pending
            .drain(..)
            .partition(|esc| within(esc.asked_ms, now_ms, MAX_AGE_MS));
        for esc in &due {
            self.sent.insert(esc.key.clone(), now_ms);
        }
        EscTurn { due, expired }
    }

    /// Takes back a request whose link was busy; its age goes on.
    // `AlreadySent`: a newer one waits. `Full`: 16 wait.
    pub fn keep(&mut self, request: EscRequest) -> Result<()> {
        // It did not leave, so it does not count as sent.
        self.sent.remove(&request.key);
        if self.waits(&request.key) {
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
        self.pending
            .retain(|esc| esc.key.host != host || esc.key.herdr != herdr);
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
