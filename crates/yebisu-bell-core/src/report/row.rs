//! The row of the comparison and the words used in it.

use super::Span;
use crate::{
    desk::Outcome,
    id::{DeviceId, HostId, QuestionId},
    record::{Handed, Proof, PushStatus},
};
use serde::{Deserialize, Serialize};

/// What became of the notice of one question on one device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Certainly within [`LIMIT_MS`] after the wait began.
    Arrived,
    Late,
    /// The device alerted more than once for the same question.
    Twice,
    Never,
    /// The records cannot tell.
    Uncertain,
    /// The question ended before the notice was due and before Apple had it.
    NotNeeded,
}

/// The rule that gave a class other than arrived, late or twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Apple took the push and no receipt came. Whether the device was off,
    /// offline or broken cannot be known from here.
    AcceptedByApple,
    /// The same, but the device displayed or answered the question, so it was
    /// there. Only the alert is missing.
    NoAlertReceipt,
    RefusedByApple,
    AppleUnreachable,
    /// The push was sent, but no line says what Apple answered.
    NoResult,
    /// The hub had a paired device and pushed nothing.
    NotSent,
    HubDown,
    LinkDown,
    /// The program stopped, restarted or missed changes before Apple had the push.
    ProgramStopped,
    /// Too many questions were open, and this one had to go, while its agent
    /// waited.
    NoRoom,
    /// The device was alerted but could not open the question.
    NotOpened,
    /// Only the note that the question had ended arrived.
    OnlyGone,
    /// The error of the delay reaches across the limit.
    Clock,
    /// A receipt names a push whose line is missing.
    PushLineMissing,
    EndedBeforeSent,
    /// The note that it had ended replaced the notice on the way.
    EndedOnTheWay,
    DeviceRevoked,
    /// The device was alerted for the question that this one replaced.
    Replaces,
}

/// How a wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    Device,
    Terminal,
    Expiry,
    AgentGone,
    /// The program had no place for it among its open questions.
    NoRoom,
    /// The program gave up the question by stopping, restarting or missing
    /// changes. The agent may still have waited.
    Program,
}

impl Ended {
    /// Whether the agent may still have waited: the end is one of the program's
    /// own making, so it excuses no notice that did not come.
    pub(super) fn is_ours(self) -> bool {
        matches!(self, Self::Program | Self::NoRoom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    pub by: Ended,
    pub after: Span,
}

/// One question on one device. Every [`Span`] counts from the moment the agent
/// began to wait.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub question: QuestionId,
    /// On the wall clock of the host where the agent runs.
    pub asked_ms: i64,
    pub host: HostId,
    pub host_name: String,
    pub agent: String,
    pub source: String,
    /// `approval`, `choice`, `plan` or `text`.
    pub kind: String,
    pub answerable: bool,
    pub device: DeviceId,
    pub device_kind: String,

    /// The first push that asked.
    pub sent: Option<Span>,
    /// Pushes that asked, and how many of them the device alerted for.
    pub pushes: u32,
    pub received: u32,
    /// `accepted` if Apple took any of them, else its last answer.
    pub apple: Option<PushStatus>,
    /// Apple's reason word, or why the hub sent nothing, such as `no_token`.
    pub push_reason: Option<String>,
    /// When the device was first alerted with a question it could open,
    /// corrected to the host's clock.
    pub notice: Option<Span>,
    /// The device's clock contradicts the order of the lines, so the time of the
    /// alert comes from the lines alone.
    pub clock_conflict: bool,
    /// When the hub learned of the alert, also of one without a question.
    pub reported: Option<Span>,
    pub shown: Option<Span>,

    /// The next five are about this device's own answer.
    pub pressed: Option<Span>,
    pub answer_received: Option<Span>,
    pub decided: Option<Span>,
    pub outcome: Option<Outcome>,
    pub surface: Option<String>,
    pub handed_over: Option<Span>,
    pub handed: Option<Handed>,
    /// Who had allowed a call that was `started`, once the agent said so.
    pub proved: Option<Proof>,
    pub resumed: Option<Span>,

    pub ended: Option<End>,
    pub class: Class,
    pub reason: Option<Reason>,
    /// False while a receipt could still arrive and change the class.
    pub settled: bool,
}
