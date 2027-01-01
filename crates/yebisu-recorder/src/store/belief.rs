//! Whether the wall clock can be believed. Recordings go by their age and nothing
//! brings them back, so one wrong look at the clock must not decide it: a clock
//! that is suddenly far ahead has to hold for a day in which the recorder runs.
//!
//! What was found out is in the journal, for the clock can be wrong at every
//! start of a host.

use super::{Moment, journal::Line};
use crate::journal::Fact;

const DAY: u64 = 86_400_000;
/// A clock further ahead than this is doubted. A host that was off for longer
/// keeps old recordings for a day more, which is no harm.
const AHEAD: u64 = DAY;
/// How long a doubted clock has to hold.
const HOLDS: u64 = DAY;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Belief {
    /// What the clock should show; `None` until it was seen once.
    expected: Option<Moment>,
    /// The steady clock at the last look.
    steady: Moment,
    doubt: Option<Doubt>,
}

/// A clock that is far ahead.
#[derive(Debug, Clone, Copy)]
struct Doubt {
    /// What it showed last.
    wall: Moment,
    /// How long it has gone on evenly while a recorder ran.
    held: u64,
}

impl Belief {
    /// What earlier runs found out. `newest`: the end of the newest recording, for
    /// a journal that says nothing.
    pub fn recall(lines: &[Line], newest: Option<Moment>) -> Self {
        let mut belief = Self::default();
        for Line { at, fact } in lines {
            match fact {
                Fact::Started { .. } => drop(belief.start(*at, Moment(0))),
                Fact::Alive { .. } | Fact::Stopped { .. } => match &mut belief.doubt {
                    None => belief.expected = Some(*at),
                    // A jump in a run is always noted before the next sign of
                    // life, so this is time that passed.
                    Some(doubt) => {
                        doubt.held += at.since(doubt.wall);
                        doubt.wall = *at;
                    }
                },
                Fact::ClockDoubted { expected } => {
                    belief.expected = Some(*expected);
                    belief.doubt = Some(Doubt { wall: *at, held: 0 });
                }
                Fact::ClockTrusted => {
                    belief.expected = Some(*at);
                    belief.doubt = None;
                }
                _ => {}
            }
        }
        belief.expected = belief.expected.or(newest);
        belief
    }

    fn is_ahead(&self, wall: Moment) -> bool {
        self.expected
            .is_some_and(|expected| wall.since(expected) > AHEAD)
    }

    /// A run starts, any time after the last one. Returns what the journal has to
    /// know.
    pub fn start(&mut self, wall: Moment, steady: Moment) -> Option<Fact> {
        self.steady = steady;
        if !self.is_ahead(wall) {
            self.expected = Some(wall);
            return self.doubt.take().map(|_| Fact::ClockTrusted);
        }
        match &mut self.doubt {
            Some(doubt) => {
                doubt.wall = wall;
                None
            }
            None => self.doubts(wall),
        }
    }

    fn doubts(&mut self, wall: Moment) -> Option<Fact> {
        self.doubt = Some(Doubt { wall, held: 0 });
        let expected = self.expected?;
        Some(Fact::ClockDoubted { expected })
    }

    /// Looks at the clock again. Returns what the journal has to know.
    pub fn look(&mut self, wall: Moment, steady: Moment) -> Option<Fact> {
        let passed = steady.since(self.steady);
        self.steady = steady;
        self.expected = self.expected.map(|expected| expected.plus(passed));
        if !self.is_ahead(wall) {
            self.expected = Some(wall);
            return self.doubt.take().map(|_| Fact::ClockTrusted);
        }
        let Some(doubt) = &mut self.doubt else {
            return self.doubts(wall);
        };
        let even = doubt.wall.plus(passed);
        if wall.since(even).max(even.since(wall)) > AHEAD {
            // It jumped once more.
            return self.doubts(wall);
        }
        doubt.wall = wall;
        doubt.held += passed;
        if doubt.held < HOLDS {
            return None;
        }
        self.expected = Some(wall);
        self.doubt = None;
        Some(Fact::ClockTrusted)
    }

    pub fn is_firm(&self) -> bool {
        self.doubt.is_none()
    }
}

#[cfg(test)]
#[path = "belief_tests.rs"]
mod tests;
