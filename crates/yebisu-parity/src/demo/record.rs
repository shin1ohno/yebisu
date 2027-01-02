//! What Herdr 2 says about one terminal, and its JSON.
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// An agent's state, in Herdr 2's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// It waits for a permission.
    Blocked,
    /// It finished its work.
    Done,
    /// Its work failed.
    Error,
    /// It has nothing to do.
    Idle,
    /// It works.
    Working,
}

impl AgentState {
    /// The word on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Error => "error",
            Self::Idle => "idle",
            Self::Working => "working",
        }
    }

    /// What it is blocked by, in Herdr 2's words.
    pub fn kind(self) -> Option<&'static str> {
        (self == Self::Blocked).then_some("permission")
    }
}

/// What an agent reports about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The agent's program, such as `claude`.
    pub app: String,
    /// What it is doing.
    pub state: AgentState,
    /// One line about it.
    pub msg: String,
    /// How far it is, in percent.
    pub progress: Option<u8>,
    /// What it works on.
    pub title: String,
}

/// The program in front in a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreground {
    /// Its command line.
    pub argv: Vec<String>,
    /// Its made-up process number.
    pub pid: i32,
}

/// One terminal, as `terminal.list` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// `t1`, or `lab/t1` on the added machine.
    pub address: String,
    /// The command it was started with.
    pub argv: Vec<String>,
    /// Its width in cells.
    pub cols: u16,
    /// Its height in cells.
    pub rows: u16,
    /// When it started, on the caller's clock.
    pub created_ms: u64,
    /// The folder it started in.
    pub cwd: String,
    /// The exit code of an ended program.
    pub exit_code: Option<i32>,
    /// When it ended, on the caller's clock.
    pub finished_ms: Option<u64>,
    /// What runs in it now.
    pub foreground: Option<Foreground>,
    /// Whether the terminal outlives a lost program.
    pub keep: bool,
    /// Labels every client shares, such as `herdr.seen`.
    pub labels: BTreeMap<String, String>,
    /// The name it was started with.
    pub name: Option<String>,
    /// The terminal whose agent started this one.
    pub parent: Option<String>,
    /// Its made-up process number.
    pub pid: i32,
    /// Why it ended: `exited` or `killed`; none while it is live.
    pub reason: Option<String>,
    /// What its agent reports; none for a shell.
    pub status: Option<Status>,
    /// When the state last changed, on the caller's clock.
    pub status_ms: u64,
    /// The title its program gave it.
    pub title: Option<String>,
    /// How many times its agent has stopped working.
    pub turn: u64,
}

impl Record {
    /// Whether its program still runs.
    pub fn live(&self) -> bool {
        self.reason.is_none()
    }

    /// The machine it runs on.
    pub fn machine(&self) -> &str {
        let other = self.address.split_once('/');
        other.map_or(super::MACHINE, |(machine, _)| machine)
    }

    /// The record on the wire.
    pub fn to_json(&self) -> Value {
        json!({
            "address": self.address,
            "argv": self.argv,
            "cols": self.cols,
            "created_ms": self.created_ms,
            "cwd": self.cwd,
            "exit_code": self.exit_code,
            "finished_ms": self.finished_ms,
            "foreground": self.foreground_json(),
            "keep": self.keep,
            "labels": self.labels,
            "name": self.name,
            "parent": self.parent,
            "pid": self.live().then_some(self.pid),
            "reason": self.reason,
            "rows": self.rows,
            "state": if self.live() { "live" } else { "finished" },
            "status": self.status_json(),
            "status_ms": self.status_ms,
            "title": self.title,
            "turn": self.turn,
        })
    }

    pub(super) fn foreground_json(&self) -> Value {
        self.foreground.as_ref().map_or(
            Value::Null,
            |fg| json!({"argv": fg.argv, "cwd": self.cwd, "name": fg.argv.first(), "pid": fg.pid}),
        )
    }

    pub(super) fn status_json(&self) -> Value {
        self.status.as_ref().map_or(Value::Null, |status| {
            json!({"app": status.app, "kind": status.state.kind(), "msg": status.msg,
                "progress": status.progress, "state": status.state.as_str(),
                "title": status.title})
        })
    }
}
