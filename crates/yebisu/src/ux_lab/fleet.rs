//! The simulated fleet as data: hosts, spaces and agents that work, ask,
//! finish and fail on a plan, and the events a run leaves behind. What an
//! agent does with its plan is in `agent.rs`, what its program looks like in
//! `face.rs`, and `host.rs` puts both on a wire.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct FleetSpec {
    pub(crate) hosts: Vec<HostSpec>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct HostSpec {
    pub(crate) name: String,
    /// Round trip to the host, milliseconds.
    #[serde(default = "default_rtt")]
    pub(crate) rtt_ms: u64,
    pub(crate) spaces: Vec<SpaceSpec>,
    /// When the host cannot be reached: from and until, seconds since the
    /// start of the fleet. Its agents go on.
    #[serde(default)]
    pub(crate) down: Vec<(f64, f64)>,
}

fn default_rtt() -> u64 {
    40
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct SpaceSpec {
    pub(crate) name: String,
    pub(crate) folder: String,
    /// The agents of each tab, side by side.
    pub(crate) tabs: Vec<Vec<AgentSpec>>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct AgentSpec {
    /// `claude`, `codex`, `gemini`; empty is a plain shell without a status.
    #[serde(default)]
    pub(crate) app: String,
    #[serde(default)]
    pub(crate) title: String,
    /// What the terminal shows from before the run.
    #[serde(default)]
    pub(crate) past: Vec<String>,
    #[serde(default)]
    pub(crate) plan: Vec<Step>,
    /// Columns and rows of the last viewer before the run.
    #[serde(default)]
    pub(crate) size: Option<(u16, u16)>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", tag = "do")]
pub(crate) enum Step {
    /// Works for `secs`, printing `lines` spread over that time.
    Work {
        secs: f64,
        #[serde(default)]
        lines: Vec<String>,
    },
    /// Works until `World::begin`: for what has to come a set time after the
    /// app lists the whole fleet, however long it took to connect.
    Hold,
    /// Waits for an answer.
    Ask(Question),
    Done {
        #[serde(default)]
        msg: String,
    },
    Fail {
        #[serde(default)]
        msg: String,
    },
    /// Waits for a prompt; anything sent with Return starts work again.
    Idle,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct Question {
    /// `permission`, `question` or `auth`, as herdr-core reports it.
    pub(crate) kind: String,
    /// The text the status report carries: what a real integration sends,
    /// which often leaves the command out.
    pub(crate) msg: String,
    /// What the terminal shows above the options.
    #[serde(default)]
    pub(crate) screen: Vec<String>,
    /// Numbered options; none means that text is asked for.
    #[serde(default)]
    pub(crate) options: Vec<String>,
    /// A dim line under each option, for the questions that have them.
    #[serde(default)]
    pub(crate) notes: Vec<String>,
    /// The option (from 1) that Escape means and that ends the agent's turn.
    #[serde(default)]
    pub(crate) no: Option<usize>,
    /// The right option (from 1), known to the task and never to the app.
    #[serde(default)]
    pub(crate) want: Option<usize>,
    /// The free text the owner means to send.
    #[serde(default)]
    pub(crate) text: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Shell,
    Working,
    Waiting,
    Done,
    Failed,
    Idle,
}

/// What happened to an agent, for the score.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub(crate) enum Happened {
    /// Also the phase each agent starts in, at second 0.
    Phase {
        phase: Phase,
    },
    /// An answer arrived while the agent waited; `right` when it is the one
    /// the task wants. `step` tells the questions of one agent apart.
    Answered {
        step: usize,
        answer: String,
        right: bool,
    },
    /// Keys that nothing on the terminal asked for and that did nothing.
    Stray {
        keys: usize,
    },
    /// Escape or Control-C stopped an agent at work.
    Interrupted,
    /// A prompt sent to an agent, with the number of pictures in it.
    Prompted {
        text: String,
        pictures: usize,
    },
    /// A command line run in a plain shell.
    Ran {
        command: String,
    },
    /// An agent program started in a terminal.
    Started {
        app: String,
    },
    /// A terminal made or ended during the run.
    Opened,
    Closed,
}
