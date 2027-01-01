//! The origin's interface: the same for this host and, through a link, for
//! every other host. One task owns the desk behind it.
//!
//! - [`task`]: the owner task behind a local [`OriginHandle`];
//! - `answers`: its part that decides an answer and hands it over once;
//! - `questions`, `admit`, `journal`, `outbox`: what it keeps, how an ask
//!   becomes a card, its lines in the record, and its events for the hub;
//! - `agents`: one list out of what all sources say;
//! - `post`: the way of a request, which is taken in time or not at all;
//! - [`terminal`]: what this host's terminals must be able to do;
//! - `typing`: what the open app types into them, in order.

mod admit;
mod agents;
mod answers;
mod care;
mod journal;
mod outbox;
mod post;
mod questions;
pub mod signs;
pub mod task;
pub mod terminal;
mod typing;

pub(crate) use typing::{MAX_TEXT, NO_RIGHT};

use crate::{Error, Result, source::Acts};
use post::{NoResult, Posted, Way};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot, watch};
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    desk::{Closed, Outcome},
    fleet::Agent,
    id::{DeviceId, Epoch, HostId, QuestionId, RequestId},
    trust::DeviceKeys,
};

/// Requests waiting for one origin; a full queue refuses instead of growing.
pub const REQUESTS: usize = 256;

/// The devices whose answers count. Replaced as a whole when one is paired or
/// revoked, so a revocation is complete the moment it is visible.
pub type Roster = watch::Receiver<Arc<HashMap<DeviceId, DeviceKeys>>>;

/// The working-tree changes of the agent's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub base: String,
    pub total: u32,
    pub truncated: bool,
    pub files: Vec<ChangedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    /// `added`, `modified`, `deleted`, `renamed`, `untracked`.
    pub status: String,
    pub added: u32,
    pub removed: u32,
    pub truncated: bool,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    /// `context`, `added`, `removed`, `hunk`.
    pub kind: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

/// A terminal screen as styled runs, in the pinned fork's `term_screen` shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub rev: u64,
    /// At most 1,000.
    pub columns: u16,
    pub rows: Vec<Vec<Run>>,
    /// The terminal has more, on the right or above.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dim: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inverse: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// What a person types into a terminal from the open app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// Key names such as `enter`, `ctrl+c`, `up`, or one character.
    Keys(Vec<String>),
    Text(String),
}

/// What the hub asks of an origin.
#[derive(Debug)]
pub enum OriginRequest {
    Answer {
        answer: Box<Answer>,
        reply: oneshot::Sender<Outcome>,
    },
    Evidence {
        question: QuestionId,
        reply: oneshot::Sender<Result<String>>,
    },
    Changes {
        question: QuestionId,
        reply: oneshot::Sender<Result<Changes>>,
    },
    Screen {
        agent: String,
        since: Option<u64>,
        wait_ms: u64,
        reply: oneshot::Sender<Result<Screen>>,
    },
    Input {
        /// Who types. No signature covers it: a hub could name any device.
        device: DeviceId,
        agent: String,
        input: Input,
        reply: oneshot::Sender<Result<()>>,
    },
}

/// What an origin tells its hub, in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginEvent {
    /// Replaces everything known about this origin.
    Snapshot {
        name: String,
        epoch: Epoch,
        cards: Vec<Card>,
        agents: Vec<Agent>,
    },
    Asked {
        card: Box<Card>,
        /// Somebody was at the terminal: the devices are to be told only this
        /// much later, if the question is still open then.
        held_ms: u64,
        /// An earlier question about the very same request, which was withdrawn
        /// although its agent went on waiting.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeats: Option<QuestionId>,
    },
    Closed {
        question: QuestionId,
        reason: Closed,
        /// The press that closed it, when a device did.
        by: Option<(DeviceId, RequestId)>,
        /// That press ended as [`Outcome::Started`].
        #[serde(default)]
        started: bool,
    },
    Agents(Vec<Agent>),
}

impl OriginEvent {
    /// A question that the devices hear of at once.
    pub fn asked(card: Card) -> Self {
        Self::Asked {
            card: Box::new(card),
            held_ms: 0,
            repeats: None,
        }
    }
}

/// A way to one origin, local or linked.
#[derive(Clone, Debug)]
pub struct OriginHandle {
    pub host: HostId,
    way: Way,
    /// Of this host. A linked one keeps its own.
    acts: Acts,
}

impl OriginHandle {
    pub fn new(host: HostId) -> (Self, mpsc::Receiver<OriginRequest>) {
        let (requests, receiver) = mpsc::channel(REQUESTS);
        let way = Way::Queue(requests);
        let acts = Acts::default();
        (Self { host, way, acts }, receiver)
    }

    /// To the owner task of this host, which must begin within `patience`.
    fn local(host: HostId, patience: Duration) -> (Self, mpsc::Receiver<Posted>) {
        let (requests, receiver) = mpsc::channel(REQUESTS);
        let way = Way::Owner { requests, patience };
        let acts = Acts::default();
        (Self { host, way, acts }, receiver)
    }

    async fn ask<T>(
        &self,
        request: impl FnOnce(oneshot::Sender<Result<T>>) -> OriginRequest,
    ) -> Result<T> {
        let (reply, receiver) = oneshot::channel();
        self.way
            .send(request(reply), receiver)
            .await
            .map_err(|_| Error::HostUnreachable)?
    }

    /// Never queues behind a dead origin: what cannot be decided now is refused.
    /// `HostUnreachable` means that this answer was not and will not be applied.
    /// Dropping the future gives the answer up, unless it is already on its way
    /// to the agent.
    pub async fn answer(&self, answer: Answer) -> Outcome {
        let (reply, receiver) = oneshot::channel();
        let request = OriginRequest::Answer {
            answer: Box::new(answer),
            reply,
        };
        match self.way.send(request, receiver).await {
            Ok(outcome) => outcome,
            Err(NoResult::Refused) => Outcome::HostUnreachable,
            // Lost after it was taken: it may or may not have been applied.
            Err(NoResult::Lost) => Outcome::Unknown,
        }
    }

    pub async fn evidence(&self, question: QuestionId) -> Result<String> {
        self.ask(|reply| OriginRequest::Evidence { question, reply })
            .await
    }

    pub async fn changes(&self, question: QuestionId) -> Result<Changes> {
        self.ask(|reply| OriginRequest::Changes { question, reply })
            .await
    }

    pub async fn screen(&self, agent: String, since: Option<u64>, wait_ms: u64) -> Result<Screen> {
        self.ask(|reply| OriginRequest::Screen {
            agent,
            since,
            wait_ms,
            reply,
        })
        .await
    }

    /// What is being done at the agents of this host for its devices.
    pub(crate) fn acts(&self) -> &Acts {
        &self.acts
    }

    /// `device` must still be one of this host's when the input is typed.
    pub async fn input(&self, device: DeviceId, agent: String, input: Input) -> Result<()> {
        self.ask(|reply| OriginRequest::Input {
            device,
            agent,
            input,
            reply,
        })
        .await
    }
}
