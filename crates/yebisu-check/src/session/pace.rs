//! How long the rest takes: the catalog's plan at the owner's own pace.
use super::Session;
use serde::{Deserialize, Serialize};

/// The plan counts like so many seconds already done, so the first gestures do
/// not make the forecast jump.
const PLAN: f64 = 300.0;
/// A gesture counts as so many times its plan at most: a telephone call says
/// nothing about the pace.
const MOST: f64 = 3.0;

/// The gestures the owner did so far, skipped ones aside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pace {
    planned: f64,
    spent: f64,
    /// When the running gesture came up, its setup page included. Unknown after
    /// a relaunch until the clock goes on.
    #[serde(skip)]
    since: Option<u64>,
}

impl Pace {
    pub(super) fn arrive(&mut self, ms: u64) {
        self.since.get_or_insert(ms);
    }

    /// The running gesture ends without having been done.
    pub(super) fn leave(&mut self) {
        self.since = None;
    }

    pub(super) fn done(&mut self, planned: u32, ms: u64) {
        let Some(since) = self.since.take() else {
            return;
        };
        let planned = f64::from(planned);
        let spent = ms.saturating_sub(since) as f64 / 1000.0;
        self.planned += planned;
        self.spent += spent.min(planned * MOST);
    }

    /// `seconds` of the plan as this owner takes them.
    fn of(&self, seconds: u32) -> u32 {
        let pace = (PLAN + self.spent) / (PLAN + self.planned);
        (f64::from(seconds) * pace).round() as u32
    }
}

impl Session {
    /// Planned seconds still ahead, the running gesture included.
    pub fn seconds_left(&self) -> u32 {
        let gestures = &self.catalog.gestures;
        let ahead = gestures.iter().skip(self.ahead());
        self.gesture()
            .into_iter()
            .chain(ahead)
            .map(|gesture| gesture.seconds)
            .sum()
    }

    /// `planned` seconds of the catalog at the pace of the gestures done so far.
    pub fn at_own_pace(&self, planned: u32) -> u32 {
        self.pace.of(planned)
    }
}
