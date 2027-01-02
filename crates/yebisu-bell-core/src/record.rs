//! The host record: one JSON object per line, synced before the effect it
//! describes. It holds identifiers and times, never question text, answers,
//! tokens or keys, so it can be read and compared without care.

use crate::{
    desk::{Closed, HandOver, Outcome},
    id::{DeviceId, Epoch, HostId, PushId, QuestionId, RequestId},
    trust::Level,
};
use serde::{Deserialize, Serialize};

/// One line. `seq` counts within one record without a hole; a hole means the
/// file was damaged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub seq: u64,
    /// Wall clock of the host that writes the record.
    pub at_ms: u64,
    pub mono_ms: u64,
    pub epoch: Epoch,
    #[serde(flatten)]
    pub event: Event,
}

/// Why a wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndedBy {
    Device,
    Terminal,
    Expiry,
    AgentGone,
    /// Too many questions were open, so this one gave its place away or never
    /// had one. The agent still waits at its terminal.
    NoRoom,
}

/// What a device says it did with a push.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seen {
    /// The notification extension ran.
    Received,
    /// The app displayed the card.
    Shown,
    /// The person answered.
    Pressed,
    /// The notice was removed.
    Cleared,
}

/// What Apple said about one attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushStatus {
    /// Accepted by Apple. This does not mean it arrived.
    Accepted,
    /// The token is dead; the device must register again.
    Gone,
    Limited,
    Rejected,
    /// No answer from Apple.
    Unreachable,
    /// Not sent, because the question had already ended.
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushPurpose {
    Ask,
    Gone,
    Activity,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum Event {
    Start {
        host: HostId,
        version: String,
    },
    Stop {},
    /// Changes of one source may have been missed; its questions were withdrawn.
    Gap {
        source: String,
    },
    /// An agent started waiting. `seen_ms` is when the source first saw it.
    Wait {
        question: QuestionId,
        host: HostId,
        agent: String,
        source: String,
        kind: String,
        /// False when a device can show it but not answer it.
        answerable: bool,
        seen_ms: u64,
        expires_ms: u64,
        /// Somebody was at the terminal, so the devices were to be told only
        /// this much later. Left out when it is zero.
        #[serde(default, skip_serializing_if = "is_zero")]
        held_ms: u64,
    },
    PushSent {
        push: PushId,
        purpose: PushPurpose,
        question: Option<QuestionId>,
        device: DeviceId,
        attempt: u8,
    },
    PushResult {
        push: PushId,
        device: DeviceId,
        attempt: u8,
        status: PushStatus,
        /// Apple's reason word, such as `BadDeviceToken`.
        reason: Option<String>,
        took_ms: u64,
    },
    AnswerReceived {
        question: QuestionId,
        device: DeviceId,
        request: RequestId,
        level: Level,
        surface: String,
        /// The device's own clock; compared, never trusted.
        sent_ms: u64,
    },
    AnswerDecided {
        question: QuestionId,
        device: DeviceId,
        request: RequestId,
        /// SHA-256 of the signed bytes, so a retry after a restart is recognised.
        content: String,
        outcome: Outcome,
    },
    /// Synced before the answer is handed to the agent.
    Committed {
        question: QuestionId,
        device: DeviceId,
        request: RequestId,
        content: String,
    },
    HandedOver {
        question: QuestionId,
        request: RequestId,
        result: Handed,
    },
    /// The agent has said who allowed a call whose hand-over ended as
    /// `started`. It changes no reply; the report counts by it.
    Proved {
        question: QuestionId,
        request: RequestId,
        result: Proof,
    },
    Resolved {
        question: QuestionId,
        by: EndedBy,
        reason: Closed,
    },
    /// Envelopes that no paired device had signed, or that were no envelopes at
    /// all, since the last such line. They are counted and not written one by
    /// one, or whoever can reach the port could fill the disk.
    RefusedUnsigned {
        count: u64,
    },
    /// The agent was seen working again, at `seen_ms`. The line can be later:
    /// the result of the hand-over is written first.
    Resumed {
        question: QuestionId,
        seen_ms: u64,
    },
    Receipt {
        push: PushId,
        question: Option<QuestionId>,
        device: DeviceId,
        seen: Seen,
        /// On the device's clock.
        device_ms: u64,
        /// What to add to get this host's clock, measured at the last contact.
        offset_ms: i64,
        /// Half the round trip of that measurement: the error of the offset.
        error_ms: u64,
        opened: bool,
        surface: String,
    },
    DevicePaired {
        device: DeviceId,
        kind: String,
        /// On a satellite: the device that vouched for it. Left out when a
        /// person let it in at this host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<DeviceId>,
    },
    DeviceRevoked {
        device: DeviceId,
    },
    LinkUp {
        host: HostId,
    },
    LinkDown {
        host: HostId,
    },
}

fn is_zero(ms: &u64) -> bool {
    *ms == 0
}

/// [`HandOver`] as it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handed {
    Applied,
    Started,
    Lost,
    Unknown,
}

impl Handed {
    /// What a hand-over came to, once the agent has said who allowed the call.
    pub fn with(self, proof: Option<Proof>) -> Self {
        match (self, proof) {
            (Self::Started, Some(Proof::Applied)) => Self::Applied,
            (Self::Started, Some(Proof::Lost)) => Self::Lost,
            (result, _) => result,
        }
    }
}

impl From<HandOver> for Handed {
    fn from(result: HandOver) -> Self {
        match result {
            HandOver::Applied => Self::Applied,
            HandOver::Started => Self::Started,
            HandOver::Lost => Self::Lost,
            HandOver::Unknown => Self::Unknown,
        }
    }
}

/// Who allowed a call that had started: the device, or somebody at the terminal
/// who was faster.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    Applied,
    Lost,
}
