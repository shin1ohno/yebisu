//! What the discovery poll says about the agents on a host beside its
//! terminals (`discover.py`, the `agents` line): the answer deck shows it as
//! notices and as what it cannot see. All of it is untrusted text.
use super::Session;
use serde_json::Value;
use std::sync::Arc;

/// Records of one host; the script sends fewer.
const MAX: usize = 64;

/// A Claude Code session that notes about itself that it waits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WaitingAgent {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) cwd: String,
    /// The command that reaches a background session.
    pub(crate) attach: String,
    /// Its terminal, when one of a running server shows it; else empty.
    pub(crate) session: String,
    pub(crate) terminal: String,
    /// Milliseconds since 1970, or 0.
    pub(crate) since: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HostAgents {
    /// The deck's helper is installed.
    pub(crate) helper: bool,
    /// The helper's `watch` runs, which reads Codex's questions.
    pub(crate) watch: bool,
    /// Codex's daemon has its socket there.
    pub(crate) codex: bool,
    pub(crate) waiting: Vec<WaitingAgent>,
    /// Agents whose terminal reports no status: session, address, agent.
    pub(crate) silent: Vec<(String, String, String)>,
    /// How many of either did not fit.
    pub(crate) more: usize,
}

/// The `agents` line of a discovery output, if there is one.
pub(super) fn parse(output: &[u8]) -> Option<Arc<HostAgents>> {
    let mut lines = output.split(|byte| *byte == b'\n');
    let line = lines.find_map(|line| {
        let line = serde_json::from_slice::<Value>(line).ok()?;
        line.get("agents")
            .filter(|agents| agents.is_object())
            .cloned()
    })?;
    let flag = |name: &str| line[name].as_bool().unwrap_or_default();
    let list = |name: &str| line[name].as_array().into_iter().flatten().take(MAX);
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let waiting = list("waiting").map(|record| WaitingAgent {
        id: text(&record["id"]),
        name: text(&record["name"]),
        cwd: text(&record["cwd"]),
        attach: text(&record["attach"]),
        session: text(&record["session"]),
        terminal: text(&record["terminal"]),
        since: record["since"].as_u64().unwrap_or_default(),
    });
    let silent = list("silent").map(|agent| (text(&agent[0]), text(&agent[1]), text(&agent[2])));
    let more = line["more"].as_u64().unwrap_or_default();
    Some(Arc::new(HostAgents {
        helper: flag("helper"),
        watch: flag("watch"),
        codex: flag("codex"),
        waiting: waiting.collect(),
        silent: silent.collect(),
        more: usize::try_from(more).unwrap_or(usize::MAX),
    }))
}

impl Session {
    /// What the last discovery poll said about its host's agents; `None`
    /// before the first, after failed ones, and for a host without python3.
    pub(crate) fn agents(&self) -> Option<Arc<HostAgents>> {
        self.sessions
            .try_lock()
            .ok()
            .and_then(|lists| lists.discovery.agents.clone())
    }

    /// The terminals that report `blocked` in the last list.
    pub(crate) fn blocked(&self) -> Vec<crate::ask::notice::Blocked> {
        crate::ask::notice::from_statuses(
            self.name(),
            &self.statuses().unwrap_or_default(),
            &self.pids(),
            &self.views(),
            &self.statuses.folders(),
        )
    }

    /// The terminals that report `blocked` in the sessions of the last
    /// discovery that are not `shown`, by session and address.
    pub(crate) fn blocked_elsewhere(
        &self,
        shown: &std::collections::BTreeSet<String>,
    ) -> Vec<(String, String)> {
        use sheprd_core_client::wire::StatusState::Blocked;
        let Ok(lists) = self.sessions.try_lock() else {
            return Vec::new();
        };
        let rows = lists.discovery.rows.iter().flatten();
        let others = rows.filter(|row| !shown.contains(&row.name));
        let blocked = others.flat_map(|row| {
            let waits = row.statuses.iter().filter(|status| {
                status
                    .status
                    .as_ref()
                    .is_some_and(|own| own.state == Blocked)
            });
            waits.map(|status| (row.name.clone(), status.address.clone()))
        });
        blocked.take(MAX).collect()
    }

    /// Spaces that run and that could not be read: this one when its list keeps
    /// failing, and those of the last discovery that are not `shown`. One that
    /// is stopped has no agent that waits.
    pub(crate) fn unread_spaces(&self, shown: &std::collections::BTreeSet<String>) -> usize {
        let own = usize::from(self.statuses.is_lost());
        let Ok(lists) = self.sessions.try_lock() else {
            return own;
        };
        let discovery = &lists.discovery;
        let rows = discovery.rows.iter().flatten();
        rows.filter(|row| {
            let known = shown.contains(&row.name) || discovery.unanswered.contains(&row.name);
            !row.confirmed && !known
        })
        .count()
            + own
    }

    /// The last discovery poll failed.
    pub(crate) fn discovery_failed(&self) -> bool {
        self.sessions
            .try_lock()
            .is_ok_and(|lists| lists.discovery.failed)
    }
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
