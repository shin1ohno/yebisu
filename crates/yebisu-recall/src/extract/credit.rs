//! Lines that may be written although no rule demands them.

use crate::model::Moment;
use std::collections::HashMap;

/// Kinds that are counted at once. When there are more, all start anew: a
/// program with so many kinds pays for every line with output of its own.
pub(super) const KINDS: usize = 1024;

/// Points for each kind of row: every line costs one, and they come back
/// slowly. So a burst is written whole, and what repeats all night is not
/// written thirty times a second; and neither uses up what the other has.
pub(super) struct Credit {
    full: u64,
    /// Time in which one point comes back.
    every: u64,
    /// Points left, and until when they were counted.
    kinds: HashMap<u64, (u64, Moment)>,
}

impl Credit {
    pub fn new(full: u64, every: u64) -> Self {
        Self {
            full,
            every,
            kinds: HashMap::new(),
        }
    }

    /// Takes a point for a row of this kind, if there is one.
    pub fn spend(&mut self, kind: u64, now: Moment) -> bool {
        if self.kinds.len() >= KINDS && !self.kinds.contains_key(&kind) {
            let refill = self.full * self.every;
            self.kinds
                .retain(|_, (left, counted)| *left * self.every + now.since(*counted) < refill);
            if self.kinds.len() >= KINDS {
                self.kinds.clear();
            }
        }
        let (left, counted) = self.kinds.entry(kind).or_insert((self.full, now));
        let earned = now.since(*counted) / self.every;
        *left = left.saturating_add(earned).min(self.full);
        *counted = counted.plus(earned * self.every);
        let has = *left > 0;
        *left -= u64::from(has);
        has
    }

    #[cfg(test)]
    pub fn kinds(&self) -> usize {
        self.kinds.len()
    }
}
