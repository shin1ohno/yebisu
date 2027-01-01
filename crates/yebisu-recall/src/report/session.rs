//! What the record of an agent's session says happened: Claude Code and Codex
//! write one for themselves, and it states what a screen only shows in part.
//! The host reads them when the owner allows it, and masks them first.

use crate::model::{Moment, Place, Record, TerminalUid};
use serde::{Deserialize, Serialize};

/// The record of one session, as far as it is about the night.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub uid: TerminalUid,
    /// `address` is the record's own, `parent` that of the session that started
    /// it, and the label `thread` the agent's id of the session.
    pub record: Record,
    /// In the order of the record.
    pub facts: Vec<Fact>,
}

/// One thing that happened, at the place whose lines show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub place: Place,
    pub kind: FactKind,
}

/// Every text is masked and short. It is on one line, but for what the agent said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    /// From here on the agent works in this directory.
    Moved { to: String },
    /// The person, or the agent above this one, asked for something.
    Prompt { text: String },
    /// A shell command ended. The place is its result; it began at `began`.
    Command {
        text: String,
        began: Moment,
        outcome: Outcome,
        /// The last rows that it printed.
        output: Vec<String>,
    },
    /// A command made a commit. `hash` is `None` when the output left it out
    /// (`-q`, or only its last lines were kept).
    Commit {
        hash: Option<String>,
        subject: String,
    },
    /// `pull` is its URL, or `#12` or nothing when the record only has that.
    PullRequest { pull: String, act: PullAct },
    /// The agent waits for the person's answer to these.
    Asked { questions: Vec<Question> },
    /// `text` is the answer, when the record has it.
    Answered { text: String },
    /// The agent said this, whole and line by line. The latest one before a turn
    /// ends is its result.
    Said { text: String },
    /// The agent stopped working and waits. `text` is what the program showed
    /// when a limit or an error stopped it, else empty. A record that marks no
    /// ends is told so with the next prompt, at the place of the agent's last
    /// words; the same turn told again replaces the first.
    TurnEnded {
        turn: u64,
        how: TurnEnd,
        text: String,
    },
    /// From here on this many bytes of the record are missing, or an amount
    /// that nobody can tell: a damaged line, one above 16 MB, the end of a file
    /// above 1 GB, a file that cannot be read, an output that is gone.
    Unread { bytes: Option<u64> },
}

/// A question of a dialog, with the answers it offers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    /// The code is known when the record states it.
    Failed(Option<i32>),
    /// The person did not allow it.
    Refused,
    /// The person stopped it.
    Interrupted,
    /// It ended, and the record does not say how.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullAct {
    Created,
    Merged,
    /// The agent named it in what it said.
    Named,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    Finished,
    Interrupted,
    /// A usage or spending limit.
    Limit,
    Failed,
}
