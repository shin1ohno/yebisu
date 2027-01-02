//! Counts broken messages: a few are repaired by `RESYNC`, more end the link.

use std::{collections::VecDeque, time::Instant};

use crate::limits::{MAX_STRIKES, STRIKE_WINDOW};

/// What to do about a refused message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Resync,
    Close,
}

/// The refused messages of the last minute.
#[derive(Debug, Default)]
pub struct Strikes {
    at: VecDeque<Instant>,
}

impl Strikes {
    /// Counts one at `now`.
    pub fn add(&mut self, now: Instant) -> Verdict {
        let old = |at: &mut Instant| now.saturating_duration_since(*at) >= STRIKE_WINDOW;
        while self.at.pop_front_if(old).is_some() {}
        self.at.push_back(now);
        if self.at.len() >= MAX_STRIKES {
            Verdict::Close
        } else {
            Verdict::Resync
        }
    }
}
