//! What the planner needs from other modules: payloads and the host record.

use crate::{Result, apns::Push};
use std::sync::Arc;
use yebisu_bell_core::{
    card::Card,
    desk::Closed,
    fleet::{Counts, Host},
    id::{HostId, PushId, QuestionId},
    record::Event,
    trust::PublicKey,
};

/// The host record, as far as pushes need it.
pub trait PushRecord: Send + Sync + 'static {
    /// Returns when the line is on disk. A record that cannot be written is the
    /// writer's to report. Pushing goes on, because a question that nobody
    /// hears of is worse than a missing line. For the same reason the planner
    /// waits for one line at most a second; then it drops this future, which
    /// must not leave half a line behind.
    fn write(&self, event: Event) -> impl Future<Output = ()> + Send;
}

/// What every payload is made for.
#[derive(Clone, Copy, Debug)]
pub struct Addressed<'a> {
    pub seal: &'a PublicKey,
    pub push: PushId,
    /// Grows with every push to this device, also over a restart of the hub.
    pub seq: u64,
    /// Open questions on all hosts.
    pub open: u32,
    pub now_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityStep {
    /// Apple demands an alert in it. The question's own alert goes out at the
    /// same time, so this one should have no sound.
    Start,
    /// Never carries an alert.
    Update,
    /// Removes the activity at once, because a new one follows or the device is
    /// gone.
    End,
}

/// All hosts as the hub knows them. Two are equal when a Live Activity shows
/// the same for both, whatever else happened to the agents.
#[derive(Clone, Debug, Default)]
pub struct Fleet {
    hosts: Arc<Vec<Host>>,
    rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    host: HostId,
    name: String,
    counts: Counts,
    reachable: bool,
}

impl PartialEq for Fleet {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows
    }
}

impl Eq for Fleet {}

impl Fleet {
    pub fn new(hosts: Arc<Vec<Host>>) -> Self {
        let rows = hosts.iter().map(|host| Row {
            host: host.host,
            name: host.name.clone(),
            counts: Counts::of(&host.agents),
            reachable: host.reachable,
        });
        Self {
            rows: rows.collect(),
            hosts,
        }
    }

    pub fn hosts(&self) -> &[Host] {
        &self.hosts
    }

    pub fn total(&self) -> Counts {
        self.rows
            .iter()
            .fold(Counts::default(), |sum, row| sum.plus(row.counts))
    }
}

/// What a Live Activity shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityView {
    /// The question that has waited longest. It stays until it ends: if another
    /// one took its place, a finger already on its way would answer the wrong one.
    /// For the same reason one update without a question comes before the next.
    pub card: Option<Arc<Card>>,
    /// Also above zero in that update between two questions.
    pub open: u32,
    pub fleet: Fleet,
}

/// Builds finished pushes, sealed to the device, with their headers. Called on
/// an async task, so no IO. Errors must not quote the card.
pub trait PushBodies: Send + Sync + 'static {
    /// Not `loud` when the device was alerted for the same question before.
    fn ask(&self, to: &Addressed<'_>, card: &Card, loud: bool) -> Result<Push>;

    /// Replaces the notice of `card`, so with the same collapse identifier.
    fn gone(&self, to: &Addressed<'_>, card: &Card, reason: Closed) -> Result<Push>;

    /// Takes the place of the notice of `question` on a device that was removed.
    /// It must not say anything.
    fn farewell(&self, to: &Addressed<'_>, question: QuestionId, expires_ms: u64) -> Result<Push>;

    /// `urgent` when a question opened or closed. Apple counts urgent pushes.
    fn activity(
        &self,
        to: &Addressed<'_>,
        step: ActivityStep,
        view: &ActivityView,
        urgent: bool,
    ) -> Result<Push>;
}
