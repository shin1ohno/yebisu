//! What Herdr's clients share about an agent through its terminal's labels
//! (herdr-app's docs/labels.md). yebisu reads `herdr.pinned`.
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

pub(super) fn pinned(terminals: &[Terminal]) -> Pinned {
    terminals
        .iter()
        .filter(|terminal| is_pinned(terminal.labels.get(PINNED_LABEL).map(String::as_str)))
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
}

#[cfg(test)]
#[path = "agent_labels_tests.rs"]
mod tests;
