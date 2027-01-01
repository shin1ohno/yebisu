//! How much a pass has read, and its rests.

use super::{Pace, find::Mark};
use std::time::{Duration, Instant, SystemTime};
use yebisu_recall::model::Moment;

/// A file that has not changed for this long is as its writer left it: a last
/// line without a line break is then all there is of it.
const QUIET: Duration = Duration::from_secs(10);
/// Input between two rests.
const STRIDE: u64 = 1 << 20;

pub(super) struct Work {
    started: Instant,
    since: u64,
    read: u64,
    pace: Pace,
}

impl Work {
    pub(super) fn new(pace: Pace) -> Self {
        Self {
            started: Instant::now(),
            since: 0,
            read: 0,
            pace,
        }
    }

    /// Input was read. Whatever reads tells it here, also when it only looks
    /// for the end of something, or a long search would never rest.
    pub(super) fn did(&mut self, bytes: u64) {
        self.read += bytes;
        self.since += bytes;
        if self.since >= STRIDE {
            let rest = self.pace.rest.clamp(0.0, 100.0);
            if rest > 0.0 {
                std::thread::sleep(self.started.elapsed().mul_f32(rest));
            }
            self.since = 0;
            self.started = Instant::now();
        }
    }

    /// Input that is read a second time rests, but is no progress: a pass that
    /// counted it could reach its limit without any.
    pub(super) fn aside<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        let read = self.read;
        let done = run(self);
        self.read = read;
        done
    }

    pub(super) fn read(&self) -> u64 {
        self.read
    }

    /// The pass has read enough.
    pub(super) fn is_spent(&self) -> bool {
        self.read >= self.pace.bytes
    }
}

pub(super) fn now() -> Moment {
    let since = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    Moment(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// Whether nobody is writing this file. A date in the future is a wrong one,
/// not a reason to wait for it.
pub(super) fn is_quiet(mark: Mark) -> bool {
    now().0.abs_diff(mark.moment().0) >= QUIET.as_millis() as u64
}
