//! Codex copies a parent's history into the file of a fork or a sub-agent.
//! Those lines belong to the parent's own file and are not imported twice.
//!
//! The rules are `IndexState` of the owner's session search
//! (`vendor/memory-mcp/session_codex.py`); its conformance vectors are tests.

use super::json::{Raw, field, number, small};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Inherit {
    pub next_ordinal: u64,
    pub header_seen: bool,
    pub forked: bool,
    pub start_ordinal: Option<u64>,
    pub own_started: bool,
}

impl Inherit {
    /// Whether a line is this thread's own. `thread` is the id in the file's name.
    pub(super) fn accept(
        &mut self,
        thread: &str,
        kind: &str,
        payload: Option<&Raw>,
        ordinal: Option<&Raw>,
    ) -> bool {
        let ordinal = natural(ordinal).unwrap_or(self.next_ordinal);
        self.next_ordinal = ordinal.saturating_add(1);
        if kind == "session_meta" {
            let own = payload
                .is_some_and(|payload| small(field(payload, "id")).is_some_and(|id| id == thread));
            let (true, false, Some(payload)) = (own, self.header_seen, payload) else {
                return false;
            };
            self.header_seen = true;
            self.forked = field(payload, "forked_from_id").is_some_and(is_truthy);
            // The first name is what the session search leaves in an archive it cut.
            let start = field(payload, "ccs_index_start_ordinal")
                .or_else(|| field(payload, "subagent_history_start_ordinal"));
            if let Some(start) = natural(start) {
                self.start_ordinal = Some(start);
            }
            return true;
        }
        if kind == "session-search-tombstone" {
            return true;
        }
        if let Some(start) = self.start_ordinal {
            return ordinal >= start;
        }
        if self.forked && !self.own_started {
            // Codex applies the child's settings right after what it copied.
            self.own_started = kind == "event_msg"
                && payload.is_some_and(|payload| {
                    small(field(payload, "type")).is_some_and(|t| t == "thread_settings_applied")
                        && small(field(payload, "thread_id")).is_some_and(|id| id == thread)
                });
            return self.own_started;
        }
        true
    }
}

fn natural(raw: Option<&Raw>) -> Option<u64> {
    number(raw).and_then(|number| u64::try_from(number).ok())
}

fn is_truthy(raw: &Raw) -> bool {
    !matches!(raw.get(), "null" | "false" | "\"\"" | "0" | "[]" | "{}")
}

#[cfg(test)]
#[path = "inherit_tests.rs"]
mod tests;
