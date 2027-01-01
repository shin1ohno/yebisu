//! What Herdr 1 says about agents, as events of their terminals.

use super::api::AgentInfo;
use std::collections::BTreeMap;
use yebisu_recall::model::{Event, Status};

/// The word for states an agent went through between two looks.
pub const UNSEEN: &str = "unseen";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    app: String,
    state: String,
    msg: String,
    change: u64,
    completion: Option<u64>,
}

/// The agents of one server at the last look.
#[derive(Debug, Default)]
pub struct Agents {
    seen: BTreeMap<String, Seen>,
    /// The highest number a change of state had. One counter serves every
    /// agent of the server, so a step of it says nothing about one agent.
    top: Option<u64>,
}

impl Agents {
    /// The server is another one: its counters started again.
    pub fn restart(&mut self) {
        self.top = None;
    }

    /// What was said about a terminal was not kept: it is said again.
    pub fn forget(&mut self, terminal: &str) {
        self.seen.remove(terminal);
    }

    /// Events of every terminal whose agent changed, by terminal id.
    pub fn look(&mut self, agents: &[AgentInfo]) -> Vec<(String, Event)> {
        let mut events = Vec::new();
        let highest = agents.iter().map(|agent| agent.state_change_seq).max();
        let changed = agents
            .iter()
            .filter(|agent| {
                self.seen
                    .get(&agent.terminal_id)
                    .map_or(agent.state_change_seq > 0, |seen| {
                        seen.change != agent.state_change_seq
                    })
            })
            .count() as u64;
        // Changes that no agent shows any more: they were followed by another
        // one, or their agent is gone.
        let hidden = match (self.top, highest) {
            (Some(top), Some(highest)) => highest.saturating_sub(top).saturating_sub(changed),
            _ => 0,
        };
        let gone = self
            .seen
            .keys()
            .any(|terminal| !agents.iter().any(|agent| agent.terminal_id == *terminal));
        let mut now = BTreeMap::new();
        for agent in agents {
            let is = seen(agent);
            let was = self.seen.get(&agent.terminal_id);
            let mut say = |event| events.push((agent.terminal_id.clone(), event));
            if was.map_or(is.change > 0, |was| was.change != is.change) {
                // The same state under a new number: it left it and came back.
                let returned = was.is_some_and(|was| was.state == is.state);
                let least = if changed == 1 && !gone { hidden } else { 0 };
                let least = least.max(u64::from(returned));
                let most = hidden.max(least);
                if most > 0 {
                    say(unseen(agent, &is, least, most));
                }
            }
            if was.is_none_or(|was| {
                (&was.app, &was.state, &was.msg) != (&is.app, &is.state, &is.msg)
                    || was.change != is.change
            }) {
                say(Event::Status(Some(Box::new(status(agent, &is)))));
            }
            if let Some(turn) = is.completion
                && was.is_some_and(|was| was.completion != is.completion)
            {
                say(Event::Turn(turn));
            }
            now.insert(agent.terminal_id.clone(), is);
        }
        for terminal in self.seen.keys() {
            if !now.contains_key(terminal) {
                events.push((terminal.clone(), Event::Status(None)));
            }
        }
        self.seen = now;
        self.top = self.top.max(highest);
        events
    }
}

fn seen(agent: &AgentInfo) -> Seen {
    let app = agent.display_agent.as_ref().or(agent.agent.as_ref());
    Seen {
        app: app.cloned().unwrap_or_default(),
        state: agent.agent_status.clone(),
        msg: agent
            .state_labels
            .get(&agent.agent_status)
            .cloned()
            .unwrap_or_default(),
        change: agent.state_change_seq,
        completion: agent.completion_seq,
    }
}

fn status(agent: &AgentInfo, seen: &Seen) -> Status {
    Status {
        app: seen.app.clone(),
        state: seen.state.clone(),
        msg: seen.msg.clone(),
        title: agent.title.clone().unwrap_or_default(),
        ..Status::default()
    }
}

fn unseen(agent: &AgentInfo, seen: &Seen, least: u64, most: u64) -> Event {
    let msg = if least == most {
        format!("{least} changes of state were not seen")
    } else {
        format!("{least} to {most} changes of state were not seen")
    };
    Event::Status(Some(Box::new(Status {
        state: UNSEEN.to_owned(),
        msg,
        ..status(agent, seen)
    })))
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
