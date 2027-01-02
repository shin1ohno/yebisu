//! What a person sets out to do, and what came of it: the contract between
//! the tasks (`tasks/`) and the person who carries them out (`mind/`).
//!
//! A goal says what the owner knows beforehand and means to do. It never
//! names a control, a design or an address the owner could not know.
use serde::{Deserialize, Serialize};

/// What the owner means to answer once a question was read. The words of the
/// question tell which entry applies.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Meant {
    /// Words that must all have been read on the screen before the owner can
    /// decide, such as the command and the folder.
    pub(crate) after_reading: Vec<String>,
    /// The words of the option to choose; the number may differ.
    #[serde(default)]
    pub(crate) option: Option<String>,
    /// Free text to send instead.
    #[serde(default)]
    pub(crate) text: Option<String>,
    /// The last of `after_reading` names the space the agent works in, which
    /// the question itself does not say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) by_place: bool,
}

/// What the owner has to find out about one agent.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Finished,
    Failed,
    Waiting,
    Working,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", tag = "goal")]
pub(crate) enum Goal {
    /// Answers whoever waits. The owner is busy reading `reading` meanwhile,
    /// does not know when an agent will ask, and is done after `count`.
    Answer {
        count: usize,
        #[serde(default)]
        reading: Option<String>,
        meant: Vec<Meant>,
    },
    /// Finds out which agents finished, failed or wait, on every host.
    CatchUp { states: Vec<State> },
    /// Opens the agent or space the half-remembered words belong to, and
    /// then the one shown before, which the owner can name.
    Find {
        hint: String,
        back: bool,
        #[serde(default)]
        from: Option<String>,
    },
    /// Puts two agents of one space side by side, reads both, shows one
    /// alone, and closes what was opened for it.
    Compare { first: String, second: String },
    /// Opens a new space on `host` and starts `app` in it.
    Start { host: String, app: String },
    /// Sends a prompt, with a picture when `picture` is set.
    Prompt {
        agent: String,
        text: String,
        picture: bool,
    },
    /// Copies the output line that holds `marker`.
    Copy { agent: String, marker: String },
    /// Opens the link that holds `marker`.
    Link { agent: String, marker: String },
    /// Notices that `host` is not live any more, waits or reconnects, and
    /// answers the agent that waits there.
    Recover { host: String, meant: Vec<Meant> },
}

/// One agent of a report, as the owner would tell of it.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Report {
    /// The name as read.
    pub(crate) name: String,
    /// "space · host", when the name was not enough and that was read too.
    pub(crate) place: Option<String>,
    pub(crate) state: State,
}

/// What the owner believes at the end, for the parts the fleet cannot tell.
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Belief {
    /// Agents and the states the owner thinks they are in.
    pub(crate) states: Vec<Report>,
    /// The agent the owner thinks is on the screen.
    pub(crate) shown: Option<String>,
    /// The owner thinks the goal is reached.
    pub(crate) done: bool,
}

/// One thing the person did or waited for, with its simulated seconds.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Step {
    pub(crate) at: f64,
    pub(crate) seconds: f64,
    /// `look`, `read`, `think`, `tap`, `key`, `scroll`, `wait`, `notice`, ...
    pub(crate) what: &'static str,
    /// The control meant, the words read, or the key.
    pub(crate) on: String,
}

/// What came of a goal, as the person's own acts show it.
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Outcome {
    pub(crate) belief: Belief,
    pub(crate) taps: usize,
    pub(crate) keys: usize,
    pub(crate) scrolls: usize,
    /// When each of `taps` and `keys` was, seconds since the start.
    pub(crate) touched: Vec<f64>,
    /// Touches that hit no control, and touches that hit another than meant.
    pub(crate) dead_taps: usize,
    pub(crate) wrong_taps: usize,
    /// Seconds from an agent's question to the moment it was noticed.
    pub(crate) noticed: Vec<f64>,
    pub(crate) steps: Vec<Step>,
}
