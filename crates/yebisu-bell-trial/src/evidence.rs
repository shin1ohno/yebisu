//! What really happened in one run, written down while it happens. The oracle
//! reads only this; it has no access to the running parts.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schedule::{Kind, Stop, Terminal};
use crate::wire::answer::{Answer, Verdict};
use crate::wire::card::Card;

/// Microseconds since the run began, from one monotonic clock.
pub type Micros = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub from: Micros,
    pub to: Micros,
}

impl Span {
    pub fn before(self, other: Self) -> bool {
        self.to < other.from
    }

    pub fn overlaps(self, other: Self) -> bool {
        !self.before(other) && !other.before(self)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Evidence {
    pub schedule: String,
    pub lifetime_ms: u64,
    /// Wall clock at microsecond 0.
    pub base_ms: u64,
    pub hub: String,
    pub expect_resumed: bool,
    pub devices: Vec<DeviceFacts>,
    pub asks: Vec<AskFacts>,
    pub episodes: Vec<Episode>,
    pub attempts: Vec<Attempt>,
    pub pushes: Vec<PushFacts>,
    pub receipts: Vec<ReceiptFacts>,
    pub lives: Vec<Life>,
    pub skipped: Vec<Skipped>,
    pub record: Vec<Line>,
    /// So many of `pushes` had time to reach the record before the runner
    /// ended the program for good.
    pub settled_pushes: usize,
    /// Words that must never appear in the record or in the log.
    pub marks: Vec<String>,
    /// Things that are wrong without any comparison.
    pub findings: Vec<Finding>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceFacts {
    pub name: String,
    pub kind: Kind,
    /// As the hub named it, 32 hex digits; empty when pairing was refused.
    pub id: String,
    /// SEC1 points, base64url.
    pub everyday: String,
    pub presence: Option<String>,
    /// Times at which a working push token was registered.
    pub push_since: Option<Micros>,
    pub paired: Span,
    pub revoked: Option<Span>,
}

/// One hook process of a fake agent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AskFacts {
    pub question: String,
    pub agent: String,
    pub mark: String,
    pub tool_name: String,
    pub tool_input: Value,
    pub asked: Micros,
    pub output: String,
    pub output_at: Option<Micros>,
    pub ended_at: Option<Micros>,
    pub exit: Option<i32>,
    pub noisy: bool,
    pub terminal: Option<(Terminal, Span)>,
    /// At the first byte of output, was `committed` already in the record?
    pub committed_before_output: Option<bool>,
    /// The trial reported the tool as done after an answer had arrived.
    pub tool_ran: Option<Span>,
    /// The trial ended this agent only to clean up.
    pub swept: bool,
}

/// One question of the program, and the agent it belongs to.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Episode {
    pub id: String,
    pub question: String,
    pub seen: Micros,
    /// Which start of the program made it: an index into `lives`.
    pub life: usize,
    pub card: Card,
    /// The agent's text was on the card.
    pub marked: bool,
    /// When the runner read that the lifetime was over.
    pub expired: Option<Micros>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attempt {
    pub press: String,
    pub device: String,
    pub envelope: Answer,
    /// Set when the request was broken on purpose.
    pub broken: Option<String>,
    pub span: Span,
    /// The oracle's own check of the signature, kept because it is asked for
    /// often.
    #[serde(skip)]
    pub genuine: Option<bool>,
    /// 0 when no HTTP answer came.
    pub status: u16,
    pub verdict: Option<Verdict>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PushFacts {
    pub device: String,
    pub at: Micros,
    /// When Apple's answer was written.
    pub answered_at: Micros,
    /// Apple has answered, and an accepted push is with its device.
    pub done: bool,
    pub push: String,
    pub status: u16,
    pub reason: String,
    /// `ask`, `gone`, another word, or empty when it could not be opened.
    pub kind: String,
    pub question: String,
    pub seq: u64,
    pub digest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReceiptFacts {
    pub device: String,
    pub push: String,
    pub question: String,
    pub event: String,
    /// The push came from the hub, not from the attacker.
    pub real: bool,
    /// The batch was signed by the device.
    pub genuine: bool,
    pub acknowledged: bool,
}

/// A press of the schedule that no person could have made.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Skipped {
    pub press: String,
    pub question: String,
    pub at: Micros,
    pub why: String,
}

/// One start of the program until it ended.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Life {
    pub start: Span,
    pub stop: Option<(Stop, Span)>,
}

/// One line of the host record.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Line {
    pub file: String,
    pub number: usize,
    pub fields: Value,
}

impl Line {
    pub fn text(&self, name: &str) -> &str {
        self.fields
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn number(&self, name: &str) -> Option<u64> {
        self.fields.get(name).and_then(Value::as_u64)
    }

    pub fn event(&self) -> &str {
        self.text("event")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Worth reading; does not fail the run.
    Note,
    /// The contract is broken without a wrong answer: a missing record line, a
    /// wrong reason, an agent left waiting.
    Fault,
    /// An answer had an effect it must never have.
    Wrong,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub severity: Severity,
    /// Stable word for programs and for the table of mutants.
    pub code: String,
    /// The schedule's name of the question, when there is one.
    pub question: Option<String>,
    pub text: String,
}

impl Finding {
    pub fn new(
        severity: Severity,
        code: &str,
        question: Option<&str>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code: code.to_owned(),
            question: question.map(str::to_owned),
            text: text.into(),
        }
    }

    pub fn note(code: &str, question: Option<&str>, text: impl Into<String>) -> Self {
        Self::new(Severity::Note, code, question, text)
    }

    pub fn fault(code: &str, question: Option<&str>, text: impl Into<String>) -> Self {
        Self::new(Severity::Fault, code, question, text)
    }

    pub fn wrong(code: &str, question: Option<&str>, text: impl Into<String>) -> Self {
        Self::new(Severity::Wrong, code, question, text)
    }
}
