//! The moments that events get. They are those of the wall clock, and never step
//! back when that does.

use std::time::Instant;
use yebisu_recall::model::Moment;

/// What is recorded further ahead of the wall clock than this was dated by a clock
/// that was plainly wrong, and no other terminal is dated after it; see `store::tape::late`.
pub(crate) const WRONG: u64 = 24 * 60 * 60 * 1000;

/// The latest moment given out. While the wall clock is behind it, time goes on at
/// half its pace until the two meet: what follows has its order and, nearly, its
/// length, and a whole night with a wrong start does not become one moment.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    latest: Moment,
    /// From where time goes on at half its pace, and since when.
    behind: Option<(Moment, Instant)>,
    /// The latest moment that was not the wall clock's.
    held: Moment,
}

impl Pace {
    /// The moment of something that happens while the wall clock shows `wall`.
    pub fn at(&mut self, wall: Moment, now: Instant) -> Moment {
        // A millisecond may lie between two threads that ask at once.
        if wall.plus(1) >= self.latest {
            self.behind = None;
            self.latest = self.latest.max(wall);
            return self.latest;
        }
        let (from, since) = *self.behind.get_or_insert((self.latest, now));
        let passed = now.saturating_duration_since(since) / 2;
        let at = from.plus(u64::try_from(passed.as_millis()).unwrap_or(0));
        self.latest = self.latest.max(at);
        self.held = self.latest;
        self.latest
    }

    /// A recording goes on that an earlier run has brought as far as `last`.
    pub fn go_on_from(&mut self, last: Moment, wall: Moment, now: Instant) {
        if last > self.at(wall, now) && last.since(wall) <= WRONG {
            self.latest = last;
            self.behind = Some((last, now));
        }
    }

    pub fn held(&self) -> Moment {
        self.held
    }
}

#[cfg(test)]
#[path = "pace_tests.rs"]
mod tests;
