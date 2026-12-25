//! What Herdr's clients share about an agent through its terminal's labels
//! (herdr-app's docs/labels.md). yebisu reads `herdr.pinned`, and
//! `herdr.mute`, which silences the agent's alerts (herdr-app #1601).
//!
//! `herdr.seen` counts turns, and the pinned client's `wire::Terminal` has no
//! `turn`: without it the label says nothing. The discovery of other sessions
//! could read both, but an agent would then be judged by turns while another
//! session is shown and by its status while its own is, and one that was
//! watched to its end would turn unread at the switch.
use super::Session;
use sheprd_core_client::wire::Terminal;
use std::{collections::BTreeSet, sync::PoisonError};
use yebisu_parity::inbox::{PINNED_LABEL, is_pinned};

/// The addresses of one session's terminals that a client pinned.
pub(crate) type Pinned = BTreeSet<String>;

/// The label that mutes an agent, set as `herdr.pinned` is: not empty.
const MUTE_LABEL: &str = "herdr.mute";

pub(super) fn pinned(terminals: &[Terminal]) -> Pinned {
    labelled(terminals, PINNED_LABEL)
}

/// The addresses of one session's terminals whose alerts are muted.
pub(super) fn muted(terminals: &[Terminal]) -> Pinned {
    labelled(terminals, MUTE_LABEL)
}

fn labelled(terminals: &[Terminal], label: &str) -> Pinned {
    terminals
        .iter()
        .filter(|terminal| is_pinned(terminal.labels.get(label).map(String::as_str)))
        .map(|terminal| terminal.address.clone())
        .collect()
}

impl Session {
    /// The id of the core this session reached; `None` while it dials. It
    /// stays the same over a reconnect, unlike the connection's boot.
    pub(crate) fn core_id(&self) -> Option<String> {
        self.connection
            .get()
            .map(|backend| backend.core().hello().core.id.clone())
    }

    /// The agent that ended with its host in this session's `address`.
    pub(crate) fn lost_agent(&self, address: &str) -> Option<super::status::resume::Agent> {
        self.statuses.lost_agent(address)
    }

    /// The pinned terminals of `session`: this session's from its own list,
    /// another's from the discovery poll.
    pub(crate) fn shared_pins(&self, session: &str) -> Pinned {
        if session == self.name() {
            return self.statuses.pinned();
        }
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .discovery
            .pinned
            .get(session)
            .cloned()
            .unwrap_or_default()
    }

    /// The muted terminals of `session`, as `shared_pins`.
    pub(crate) fn shared_mutes(&self, session: &str) -> Pinned {
        if session == self.name() {
            return self.statuses.muted();
        }
        let lists = self.sessions.lock();
        let lists = lists.unwrap_or_else(PoisonError::into_inner);
        let muted = lists.discovery.muted.get(session);
        muted.cloned().unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "agent_labels_tests.rs"]
mod tests;
