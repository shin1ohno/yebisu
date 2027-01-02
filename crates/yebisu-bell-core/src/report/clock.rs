//! Time between lines of one record, of two records, and of a device.
//!
//! Every length of time is a [`Span`]: a best estimate and the bounds the
//! truth cannot leave. A rule that must not flatter uses the bound that hurts.

use crate::{id::Epoch, record::Line};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How far apart the clocks of two hosts may be when nothing in the records
/// says more. Hosts are expected to keep time with NTP.
pub const HOST_CLOCK_MS: i64 = 1_000;
/// What a device's clock may drift against the host between the moment it
/// noted and the contact that measured its offset: 10 parts in a million.
const DRIFT_PARTS: i64 = 100_000;
/// Stands for "no bound": a year.
const FAR_MS: i64 = 366 * 86_400_000;
/// No time in a record is larger than this, so sums of a few cannot overflow.
const MAX_MS: i64 = 1 << 53;
const DAY_MS: i64 = 86_400_000;

/// A length of time in milliseconds with its bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub ms: i64,
    pub low_ms: i64,
    pub high_ms: i64,
}

impl Span {
    pub const fn exact(ms: i64) -> Self {
        Self {
            ms,
            low_ms: ms,
            high_ms: ms,
        }
    }

    /// How far the truth can be from [`Span::ms`].
    pub fn error_ms(&self) -> i64 {
        (self.high_ms - self.ms).max(self.ms - self.low_ms)
    }

    pub(super) fn later_by(self, ms: i64) -> Self {
        Self {
            ms: self.ms + ms,
            low_ms: self.low_ms + ms,
            high_ms: self.high_ms + ms,
        }
    }

    /// The time from `earlier` to `self`, both counted from the same moment,
    /// where `earlier` is known to come first.
    pub(super) fn since(self, earlier: Self) -> Self {
        let low_ms = (self.low_ms - earlier.high_ms).max(0);
        let high_ms = (self.high_ms - earlier.low_ms).max(0);
        Self {
            ms: (self.ms - earlier.ms).clamp(low_ms, high_ms),
            low_ms,
            high_ms,
        }
    }

    /// The same length, when it is known not to be negative.
    pub(super) fn not_negative(self) -> Self {
        Self {
            ms: self.ms.max(0),
            low_ms: self.low_ms.max(0),
            high_ms: self.high_ms.max(0),
        }
    }
}

/// Where and when a line was written.
#[derive(Clone, Copy, Debug)]
pub(super) struct At {
    pub record: usize,
    pub position: usize,
    pub epoch: Epoch,
    pub wall: i64,
    pub mono: i64,
}

impl At {
    pub fn new(record: usize, position: usize, line: &Line) -> Self {
        Self {
            record,
            position,
            epoch: line.epoch,
            wall: bounded(line.at_ms),
            mono: bounded(line.mono_ms),
        }
    }
}

pub(super) fn bounded(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(MAX_MS).min(MAX_MS)
}

/// What a device said about one moment, on its own clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Claim {
    pub device_ms: i64,
    pub offset_ms: i64,
    pub error_ms: i64,
}

impl Claim {
    pub fn new(device_ms: u64, offset_ms: i64, error_ms: u64) -> Self {
        Self {
            device_ms: bounded(device_ms),
            offset_ms: offset_ms.clamp(-MAX_MS, MAX_MS),
            error_ms: bounded(error_ms),
        }
    }

    /// Another moment on the same clock, `apart` from when its offset was measured.
    pub fn moved(&self, device_ms: u64, apart: i64) -> Self {
        Self {
            device_ms: bounded(device_ms),
            offset_ms: self.offset_ms,
            error_ms: self.error_ms + apart / DRIFT_PARTS,
        }
    }

    /// The moment on the hub's wall clock.
    pub fn host_ms(&self) -> i64 {
        self.device_ms + self.offset_ms
    }

    /// The error of [`Claim::host_ms`] when the offset was used at `wall`.
    pub fn error_at(&self, wall: i64) -> i64 {
        self.error_ms + (wall - self.host_ms()).abs() / DRIFT_PARTS
    }
}

/// What the order of lines in two records says about hub minus satellite.
#[derive(Clone, Copy, Debug, Default)]
struct Bounds {
    low: Option<i64>,
    high: Option<i64>,
}

/// How far the hub's clock is ahead of another host's.
#[derive(Clone, Copy, Debug)]
struct Skew {
    ms: i64,
    low: i64,
    high: i64,
}

/// Compares lines across hosts. Clocks step and drift, so what was learned
/// holds for one day of the other host's clock.
#[derive(Debug, Default)]
pub(super) struct Clocks {
    hub: Option<usize>,
    learned: HashMap<(usize, i64), Bounds>,
}

impl Clocks {
    pub fn new(hub: Option<usize>) -> Self {
        Self {
            hub,
            learned: HashMap::new(),
        }
    }

    /// Learns from two lines of which `first` was certainly written earlier,
    /// because the second one is a consequence of it.
    pub fn learn(&mut self, first: &At, second: &At) {
        if first.record == second.record {
            return;
        }
        if self.hub == Some(second.record) {
            let bounds = self.learned.entry(key(first)).or_default();
            let gap = second.wall - first.wall;
            bounds.high = Some(bounds.high.map_or(gap, |high| high.min(gap)));
        } else if self.hub == Some(first.record) {
            let bounds = self.learned.entry(key(second)).or_default();
            let gap = first.wall - second.wall;
            bounds.low = Some(bounds.low.map_or(gap, |low| low.max(gap)));
        }
    }

    /// Records whose clock is certainly further from the hub's than
    /// [`HOST_CLOCK_MS`], and by how much at least.
    pub fn wrong(&self) -> Vec<(usize, i64)> {
        let mut wrong: HashMap<usize, i64> = HashMap::new();
        for ((record, _), bounds) in &self.learned {
            let ahead = bounds.low.unwrap_or(0).max(0);
            let behind = bounds.high.unwrap_or(0).min(0);
            let least = ahead.max(-behind);
            if least > HOST_CLOCK_MS {
                let held = wrong.entry(*record).or_default();
                *held = (*held).max(least);
            }
        }
        let mut wrong: Vec<_> = wrong.into_iter().collect();
        wrong.sort_unstable();
        wrong
    }

    fn skew(&self, at: &At) -> Skew {
        if self.hub == Some(at.record) {
            return Skew {
                ms: 0,
                low: 0,
                high: 0,
            };
        }
        let bounds = self.learned.get(&key(at)).copied().unwrap_or_default();
        let low = bounds.low.unwrap_or(-HOST_CLOCK_MS).max(-HOST_CLOCK_MS);
        let high = bounds.high.unwrap_or(HOST_CLOCK_MS).min(HOST_CLOCK_MS);
        if low <= high {
            return Skew {
                ms: 0_i64.clamp(low, high),
                low,
                high,
            };
        }
        // The clocks are certainly not together. Only what was seen counts, and
        // a side nothing was seen of is open.
        let (low, high) = match (bounds.low, bounds.high) {
            (Some(low), Some(high)) if low <= high => (low, high),
            (None, Some(high)) => (high - FAR_MS, high),
            (Some(low), None) => (low, low + FAR_MS),
            _ => (-FAR_MS, FAR_MS),
        };
        Skew {
            ms: 0_i64.clamp(low, high),
            low,
            high,
        }
    }

    /// The moment of a line on the hub's wall clock, as well as it is known.
    pub fn hub_wall(&self, at: &At) -> i64 {
        at.wall + self.skew(at).ms
    }

    /// The time from one line to another. Within one run it is the longer of
    /// the two clocks: the wall clock can be set back, and the monotonic one
    /// can stand still while the host sleeps.
    pub fn between(&self, from: &At, to: &At) -> Span {
        let wall = to.wall - from.wall;
        if from.record == to.record {
            let same_run = from.epoch == to.epoch;
            return Span::exact(if same_run {
                wall.max(to.mono - from.mono)
            } else {
                wall
            });
        }
        let (from, to) = (self.skew(from), self.skew(to));
        Span {
            ms: wall + to.ms - from.ms,
            low_ms: wall + to.low - from.high,
            high_ms: wall + to.high - from.low,
        }
    }
}

const fn key(at: &At) -> (usize, i64) {
    (at.record, at.wall.div_euclid(DAY_MS))
}

/// When a device did something, given that the claim cannot be right outside
/// the two lines around it. Everything is counted from one common moment.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    pub span: Span,
    /// The device's clock statement contradicts the order of the lines, so
    /// only the lines were used.
    pub conflict: bool,
}

/// Places `claim`. `not_before` and `not_after` are the lines it must lie
/// between; `not_after` was written at `wall`, when the offset was fresh.
pub(super) fn place(claim: &Claim, wall: i64, not_before: Span, not_after: Span) -> Placed {
    let age = wall - claim.host_ms();
    let error = claim.error_at(wall);
    let floor = not_before.low_ms.min(not_after.high_ms);
    let roof = not_after.high_ms;
    let low = (not_after.low_ms - age - error).max(floor);
    let high = (not_after.high_ms - age + error).min(roof);
    let conflict = low > high;
    let (low_ms, high_ms) = if conflict { (floor, roof) } else { (low, high) };
    Placed {
        span: Span {
            ms: (not_after.ms - age).clamp(low_ms, high_ms),
            low_ms,
            high_ms,
        },
        conflict,
    }
}
