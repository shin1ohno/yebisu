//! Tells the owner's devices what waits, what has ended and what all agents do.
//!
//! One task owns the state of every device; each request runs in a task of its
//! own and reports back. For one question on one device there is never more than
//! one request at a time, so the notice that a question ended cannot overtake
//! the notice that asked it. Different questions go side by side, because in a
//! burst the last one must not wait for all others.
//!
//! What is recorded, and what a missing push looks like in the record:
//! - every attempt has a `push_sent` line before it and a `push_result` after;
//! - a push that never left has the same two lines with attempt 0. That names
//!   the question, and the status says why.
//!
//! The parts: [`device`] is what a device registered, [`seam`] is what other
//! modules provide, `queue` orders the notices of one device, `activity` paces
//! its Live Activity, `line` keeps both with its tokens, `deliver` runs the
//! attempts, `probe` finds the end of an outage, `alerted` keeps a question that
//! comes back from ringing twice, `planner` ties them together.

pub mod device;
pub mod seam;

mod activity;
mod alerted;
mod bodies;
mod deliver;
mod line;
mod planner;
mod probe;
mod queue;
mod stop;

pub use bodies::Notices;
pub use device::{LiveActivity, PushDevice, TokenKind};
pub use planner::start;
pub use seam::{ActivityStep, ActivityView, Addressed, Fleet, PushBodies, PushRecord};

use crate::{Error, Result, apns::Host};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};
use yebisu_bell_core::{
    card::Card,
    desk::Closed,
    id::{DeviceId, QuestionId},
};

/// The devices that get pushes, replaced as a whole.
pub type PushDevices = watch::Receiver<Arc<Vec<PushDevice>>>;

/// Events waiting for the planner. It does no IO, so this fills only when the
/// process has other trouble; then the sender waits.
const EVENTS: usize = 256;
/// News nobody has read. More is dropped: all of it is in the record as well.
const NEWS: usize = 64;

/// What happened, in order.
#[derive(Clone, Debug)]
pub enum PushEvent {
    /// A question opened. The same question twice is told once.
    Asked {
        card: Arc<Card>,
        /// Somebody is at the terminal: the devices are alerted this much later,
        /// if the question is still open then.
        held: Duration,
        /// The question that this one repeats.
        repeats: Option<QuestionId>,
    },
    Closed {
        question: QuestionId,
        reason: Closed,
    },
}

/// What the owner of the device list or of `status` should know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushNews {
    /// Apple called the token dead. It is not used again until the device
    /// registers anew; the list itself is left to its owner.
    TokenGone {
        device: DeviceId,
        token: TokenKind,
        reason: Option<String>,
    },
    /// The token works, but in the other environment than the device said.
    WrongEnvironment {
        device: DeviceId,
        token: TokenKind,
        works_in: Host,
    },
    /// Apple does not know the token where the device says it is valid, and the
    /// key is for that environment only, so the other one cannot be asked. The
    /// device should register again: opening the app does that.
    TokenUnclear { device: DeviceId, token: TokenKind },
    /// Apple refuses the pushes themselves: key, team, topic or this host's clock.
    Refused {
        device: DeviceId,
        token: TokenKind,
        reason: Option<String>,
    },
    /// Apple takes such pushes again.
    TakenAgain { device: DeviceId, token: TokenKind },
}

/// Limits and rhythm. Tests shorten them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pace {
    /// Attempts for one push, all of them inside `within`.
    pub attempts: u8,
    pub within: Duration,
    /// Pauses between attempts are small multiples of this.
    pub pause: Duration,
    /// Pushes under way to one device.
    pub together: usize,
    /// When all attempts failed and the question is still open, a new push with
    /// one attempt follows after these times; the last one repeats. A host that
    /// was offline for a minute must not leave a question untold. After an
    /// outage the first push that gets through ends all pauses, and when there
    /// was no way to Apple at all, `probe` looks for one every few seconds.
    pub again: Vec<Duration>,
    /// Between two quiet Live Activity updates.
    pub activity_every: Duration,
    /// After a question opened or closed: how long more changes are gathered,
    /// and the least distance to the last update.
    pub activity_settle: Duration,
    pub activity_gap: Duration,
    /// An unchanged activity is repeated before it would call itself stale.
    pub activity_refresh: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            attempts: 3,
            within: Duration::from_secs(10),
            pause: Duration::from_millis(100),
            together: 8,
            again: [15, 30, 60].map(Duration::from_secs).to_vec(),
            activity_every: Duration::from_secs(10),
            activity_settle: Duration::from_millis(250),
            // Apple orders updates by whole seconds, so two must not share one.
            // Also how long an activity shows no question before the next one.
            activity_gap: Duration::from_millis(1_200),
            activity_refresh: Duration::from_secs(600),
        }
    }
}

/// The way to the planner. When the last copy is dropped, the planner sends what
/// is already in line and ends.
#[derive(Clone, Debug)]
pub struct Pushes {
    events: mpsc::Sender<PushEvent>,
    /// Nothing until the hub knows its first numbers.
    fleet: watch::Sender<Option<Fleet>>,
}

impl Pushes {
    pub async fn asked(&self, card: Arc<Card>, held: Duration) -> Result<()> {
        self.send(PushEvent::Asked {
            card,
            held,
            repeats: None,
        })
        .await
    }

    /// A question that opened in place of `earlier`, about the very same request of
    /// an agent that has waited all the time. Whoever was alerted for that one gets
    /// it without a sound.
    pub async fn asked_again(
        &self,
        card: Arc<Card>,
        held: Duration,
        earlier: QuestionId,
    ) -> Result<()> {
        let repeats = Some(earlier);
        self.send(PushEvent::Asked {
            card,
            held,
            repeats,
        })
        .await
    }

    pub async fn closed(&self, question: QuestionId, reason: Closed) -> Result<()> {
        self.send(PushEvent::Closed { question, reason }).await
    }

    /// What all hosts do; only the newest matters.
    pub fn counts(&self, fleet: Fleet) {
        let fleet = Some(fleet);
        self.fleet.send_if_modified(|known| {
            let changed = *known != fleet;
            *known = fleet;
            changed
        });
    }

    async fn send(&self, event: PushEvent) -> Result<()> {
        self.events
            .send(event)
            .await
            .map_err(|_| Error::Stopped("the push planner"))
    }
}

/// A running planner.
#[derive(Debug)]
pub struct Running {
    pub pushes: Pushes,
    pub news: mpsc::Receiver<PushNews>,
    pub task: JoinHandle<()>,
}
