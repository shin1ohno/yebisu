//! The agents shown before, latest last. An agent counts once it has stayed
//! on the terminal, or was asked for by name: on the way to an agent of
//! another host, that host's last agent shows for a moment.
use crate::shell::sidebar::AgentIdentity;
use std::time::{Duration, Instant};

/// How many agents back.
const LENGTH: usize = 20;
/// An agent nobody asked for counts as shown after this long.
const SETTLES: Duration = Duration::from_millis(400);

#[derive(Debug, Default)]
pub(crate) struct History {
    before: Vec<AgentIdentity>,
    now: Option<AgentIdentity>,
    next: Option<(AgentIdentity, Instant)>,
    /// The agent `back` went to: arriving there is not a step forward.
    returning: Option<AgentIdentity>,
}

impl History {
    /// `agent` is on the terminal; `asked` when somebody opened it by name.
    pub(super) fn shows(&mut self, agent: Option<&AgentIdentity>, asked: bool, now: Instant) {
        let Some(agent) = agent.filter(|agent| self.now.as_ref() != Some(*agent)) else {
            self.next = None;
            return;
        };
        let since = match &self.next {
            Some((next, since)) if next == agent => *since,
            _ => now,
        };
        if !asked && now.saturating_duration_since(since) < SETTLES {
            self.next = Some((agent.clone(), since));
            return;
        }
        self.next = None;
        let before = self.now.replace(agent.clone());
        if self.returning.take().as_ref() == Some(agent) {
            return;
        }
        if let Some(before) = before {
            self.before.push(before);
            if self.before.len() > LENGTH {
                self.before.remove(0);
            }
        }
    }

    /// Whether `shows` waits for the time to pass.
    pub(super) fn settles(&self) -> bool {
        self.next.is_some()
    }

    /// The agent `back` would open.
    pub(super) fn last(&self, live: impl Fn(&AgentIdentity) -> bool) -> Option<&AgentIdentity> {
        let known = |id: &&AgentIdentity| self.now.as_ref() != Some(*id) && live(id);
        self.before.iter().rev().find(known)
    }

    /// Leaves the shown agent for the one before it that is still `live`.
    pub(super) fn back(&mut self, live: impl Fn(&AgentIdentity) -> bool) -> Option<AgentIdentity> {
        while let Some(agent) = self.before.pop() {
            if self.now.as_ref() != Some(&agent) && live(&agent) {
                self.returning = Some(agent.clone());
                return Some(agent);
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
