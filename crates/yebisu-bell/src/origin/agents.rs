//! One list of agents out of what every source says. Sources see the same
//! terminal from different sides; [`AgentKey`] joins them.

use crate::source::{AgentKey, Observed, SourceName};
use std::collections::{BTreeMap, HashMap};
use yebisu_bell_core::{
    card::MAX_NAME,
    fleet::{Agent, AgentState, MAX_AGENTS},
    framed::Framed,
    id::{Digest, QuestionId},
    text,
};

/// The most agents taken from one source; what devices get is cut later, after
/// the waiting ones were put first.
const MAX_OBSERVED: usize = 1_024;
const AGENT: &str = "yebisu-bell-agent-v1";
const HEX_ID: usize = 32;

/// An agent that waits for an answer, as its question describes it.
#[derive(Clone, Debug)]
pub(super) struct Asking {
    pub question: QuestionId,
    pub agent: Option<AgentKey>,
    pub name: String,
    pub place: String,
    pub asked_ms: u64,
}

#[derive(Default)]
pub(super) struct Agents {
    observed: HashMap<SourceName, Vec<Observed>>,
    list: Vec<Agent>,
    /// The terminal behind each identifier the devices know.
    keys: HashMap<String, AgentKey>,
}

impl Agents {
    /// Replaces what `source` said before.
    pub(super) fn observe(&mut self, source: SourceName, mut agents: Vec<Observed>) {
        agents.truncate(MAX_OBSERVED);
        self.observed.insert(source, agents);
    }

    /// Joins everything again. `asking` is oldest first. Returns whether the
    /// devices would see a difference.
    pub(super) fn merge(&mut self, asking: impl Iterator<Item = Asking>, now_ms: u64) -> bool {
        let mut joined: BTreeMap<AgentKey, Agent> = BTreeMap::new();
        for source in [SourceName::Herdr, SourceName::Codex, SourceName::ClaudeHook] {
            for seen in self.observed.get(&source).into_iter().flatten() {
                let agent = joined
                    .entry(seen.key.clone())
                    .or_insert_with(|| blank(id(&seen.key)));
                // Herdr comes first: it alone knows whether somebody has looked
                // at a finished agent. Another source fills what it left open.
                if agent.state == AgentState::Unknown {
                    agent.state = seen.state;
                }
                if agent.name.is_empty() {
                    agent.name = shown(&seen.name);
                }
                if agent.place.is_empty() {
                    agent.place = shown(&seen.place);
                }
                agent.terminal |= seen.terminal;
            }
        }
        let mut outside = BTreeMap::new();
        for asking in asking {
            // Without a key nothing joins it, so it stands for itself.
            let agent = match &asking.agent {
                Some(key) => joined.entry(key.clone()).or_insert_with(|| blank(id(key))),
                None => outside
                    .entry(asking.question)
                    .or_insert_with(|| blank(question_id(&asking.question))),
            };
            // Several questions of one agent: the oldest is the one it shows.
            if agent.question.is_some() {
                continue;
            }
            // A question that can be answered is better knowledge than a
            // screen, which may lag behind.
            agent.state = AgentState::Waiting;
            agent.question = Some(asking.question);
            agent.since_ms = asking.asked_ms;
            if agent.name.is_empty() {
                agent.name = shown(&asking.name);
            }
            if agent.place.is_empty() {
                agent.place = shown(&asking.place);
            }
        }
        let keys = joined
            .iter()
            .filter(|(_, agent)| agent.terminal)
            .map(|(key, agent)| (agent.id.clone(), key.clone()))
            .collect();
        let mut list: Vec<Agent> = joined.into_values().chain(outside.into_values()).collect();
        self.keep_since(&mut list, now_ms);
        list.sort_by(|one, other| {
            rank(one)
                .cmp(&rank(other))
                .then_with(|| one.place.cmp(&other.place))
                .then_with(|| one.id.cmp(&other.id))
        });
        list.truncate(MAX_AGENTS);
        self.keys = keys;
        let changed = self.list != list;
        self.list = list;
        changed
    }

    pub(super) fn list(&self) -> &[Agent] {
        &self.list
    }

    /// The terminal of the agent that devices know as `id`.
    pub(super) fn terminal(&self, id: &str) -> Option<&AgentKey> {
        self.keys.get(id)
    }

    pub(super) fn known(&self, id: &str) -> bool {
        self.list.iter().any(|agent| agent.id == id)
    }

    /// A state lasts since it was first seen here; sources do not say when.
    fn keep_since(&self, list: &mut [Agent], now_ms: u64) {
        let before: HashMap<&str, &Agent> = self
            .list
            .iter()
            .map(|agent| (agent.id.as_str(), agent))
            .collect();
        for agent in list {
            if agent.question.is_none() {
                agent.since_ms = before
                    .get(agent.id.as_str())
                    .filter(|before| before.state == agent.state)
                    .map_or(now_ms, |before| before.since_ms);
            }
        }
    }
}

fn blank(id: String) -> Agent {
    Agent {
        id,
        name: String::new(),
        place: String::new(),
        state: AgentState::Unknown,
        since_ms: 0,
        question: None,
        terminal: false,
    }
}

fn shown(name: &str) -> String {
    text::cut(&text::clean_line(name), MAX_NAME).0
}

/// What a person wants to see first, and what survives when there are too many.
fn rank(agent: &Agent) -> u8 {
    match agent.state {
        AgentState::Waiting if agent.question.is_some() => 0,
        AgentState::Waiting => 1,
        AgentState::Finished => 2,
        AgentState::Working => 3,
        AgentState::Unknown => 4,
        AgentState::Idle => 5,
    }
}

/// Stable while the terminal lives, and says nothing about it.
pub(super) fn id(key: &AgentKey) -> String {
    let framed = Framed::new(AGENT);
    hex(match key {
        AgentKey::Herdr {
            session,
            boot,
            pane,
        } => framed.text("herdr").text(session).text(boot).text(pane),
        AgentKey::Core {
            session,
            core,
            server,
            address,
        } => framed
            .text("core")
            .text(session)
            .text(core)
            .text(server)
            .text(address),
        AgentKey::Session(session) => framed.text("session").text(session),
    })
}

fn question_id(question: &QuestionId) -> String {
    hex(Framed::new(AGENT)
        .text("question")
        .bytes(question.as_bytes()))
}

fn hex(framed: Framed) -> String {
    let mut hex = Digest::from_bytes(framed.sha256()).to_string();
    hex.truncate(HEX_ID);
    hex
}

#[cfg(test)]
mod tests;
