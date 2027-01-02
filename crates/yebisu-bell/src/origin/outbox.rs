//! What the hub hears, in order. A hub that does not keep up gets one snapshot
//! in place of everything it missed, so the queue stays bounded and the owner
//! task never waits for it.

use super::OriginEvent;
use tokio::sync::mpsc::{self, error::TrySendError};

pub(super) struct Outbox {
    events: mpsc::Sender<OriginEvent>,
    /// An event did not fit; a snapshot replaces it and everything after it.
    behind: bool,
    /// The list of agents changed; only the newest one is of interest.
    agents: bool,
    gone: bool,
}

/// What to send now that there is a place.
pub(super) enum Due {
    Snapshot,
    Agents,
}

impl Outbox {
    pub(super) fn new(capacity: usize) -> (Self, mpsc::Receiver<OriginEvent>) {
        let (events, receiver) = mpsc::channel(capacity.max(1));
        let outbox = Self {
            events,
            behind: true,
            agents: false,
            gone: false,
        };
        (outbox, receiver)
    }

    pub(super) fn send(&mut self, event: OriginEvent) {
        if self.behind {
            return;
        }
        match self.events.try_send(event) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => self.behind = true,
            Err(TrySendError::Closed(_)) => self.gone = true,
        }
    }

    pub(super) fn agents_changed(&mut self) {
        self.agents = true;
    }

    pub(super) fn wants_room(&self) -> bool {
        !self.gone && (self.behind || self.agents)
    }

    /// Waits until one event fits. Only the owner task sends, so the place is
    /// still free when it does.
    pub(super) async fn room(&mut self) {
        self.gone |= self.events.reserve().await.is_err();
    }

    /// What [`Self::room`] was for. The caller sends it at once.
    pub(super) fn take_due(&mut self) -> Option<Due> {
        let due = match (self.behind, self.agents) {
            (true, _) => Some(Due::Snapshot),
            (false, true) => Some(Due::Agents),
            (false, false) => None,
        };
        self.behind = false;
        self.agents = false;
        due
    }
}
