//! What Herdr's clients share about an agent through its terminal: the
//! labels `herdr.seen` and `herdr.pinned` (herdr-app's docs/labels.md), and
//! the turn that `herdr.seen` counts against where a list has it.
//!
//! The connected session's own list comes through the pinned client, whose
//! `wire::Terminal` has no `turn`; the discovery of other sessions reads it.
use super::Session;
use sheprd_core_client::wire::Terminal;
use std::{collections::BTreeMap, sync::PoisonError};

/// One terminal's shared labels. A missing `herdr.seen` is not 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AgentLabels {
    pub(crate) seen: Option<u64>,
    pub(crate) turn: Option<u64>,
    pub(crate) pinned: bool,
}

/// The labels of one session's terminals, by address.
pub(crate) type Labelled = BTreeMap<String, AgentLabels>;

/// The labels `terminals` carry; `turns` where the list sent them. A
/// terminal with neither is left out.
pub(super) fn read(terminals: &[Terminal], turns: &BTreeMap<String, u64>) -> Labelled {
    terminals
        .iter()
        .filter_map(|terminal| {
            let label = |name| terminal.labels.get(name).map(String::as_str);
            let labels = AgentLabels {
                seen: yebisu_parity::inbox::seen_turn(label(yebisu_parity::inbox::SEEN_LABEL)),
                turn: turns.get(&terminal.address).copied(),
                pinned: yebisu_parity::inbox::is_pinned(label(yebisu_parity::inbox::PINNED_LABEL)),
            };
            (labels != AgentLabels::default()).then(|| (terminal.address.clone(), labels))
        })
        .collect()
}

/// The `turn` of each terminal of a raw `terminal.list`.
pub(super) fn turns(terminals: &serde_json::Value) -> BTreeMap<String, u64> {
    terminals
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|terminal| {
            Some((
                terminal.get("address")?.as_str()?.to_owned(),
                terminal.get("turn")?.as_u64()?,
            ))
        })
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

    /// The shared labels of `session`'s terminals: this session's from its
    /// own list, another's from the discovery poll.
    pub(crate) fn agent_labels(&self, session: &str) -> Labelled {
        if session == self.name() {
            return self.statuses.labels();
        }
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .discovery
            .labels
            .get(session)
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "agent_labels_tests.rs"]
mod tests;
