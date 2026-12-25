//! What every host's agents are doing, as the devices see it.

use crate::{
    card::Card,
    desk::Outcome,
    id::{Epoch, HostId, QuestionId, RequestId},
};
use serde::{Deserialize, Serialize};

/// Agents one host reports at most.
pub const MAX_AGENTS: usize = 256;
/// Hosts one hub shows at most.
pub const MAX_HOSTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Working,
    /// Waiting for a person, whether or not a device can answer it.
    Waiting,
    /// Finished, and nobody has looked at it yet.
    Finished,
    Idle,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    /// Opaque, stable while the terminal lives, unique on its host.
    pub id: String,
    /// `claude`, `codex`, ...
    pub name: String,
    /// Where it runs, for a person: workspace or folder.
    pub place: String,
    pub state: AgentState,
    pub since_ms: u64,
    /// The open questions of this agent, oldest first: parallel tool calls each
    /// ask their own.
    #[serde(default)]
    pub questions: Vec<QuestionId>,
    /// Whether the app may open this agent's terminal.
    pub terminal: bool,
}

/// One host in the hub's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub host: HostId,
    pub name: String,
    pub epoch: Epoch,
    /// False while its link is down: what follows is then the last known state.
    pub reachable: bool,
    pub agents: Vec<Agent>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub waiting: u32,
    pub working: u32,
    pub finished: u32,
}

impl Counts {
    pub fn of<'a>(agents: impl IntoIterator<Item = &'a Agent>) -> Self {
        let mut counts = Self::default();
        for agent in agents {
            match agent.state {
                AgentState::Waiting => counts.waiting += 1,
                AgentState::Working => counts.working += 1,
                AgentState::Finished => counts.finished += 1,
                AgentState::Idle | AgentState::Unknown => {}
            }
        }
        counts
    }

    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            waiting: self.waiting.saturating_add(other.waiting),
            working: self.working.saturating_add(other.working),
            finished: self.finished.saturating_add(other.finished),
        }
    }
}

/// What happened to a recent question, so an app that was closed can show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub question: QuestionId,
    pub host: HostId,
    pub request: Option<RequestId>,
    pub outcome: Outcome,
    pub at_ms: u64,
}

/// `GET /v1/state`: everything a device needs after any length of silence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub v: u8,
    pub rev: u64,
    pub now_ms: u64,
    pub cards: Vec<Card>,
    pub hosts: Vec<Host>,
    pub recent: Vec<Recent>,
}
