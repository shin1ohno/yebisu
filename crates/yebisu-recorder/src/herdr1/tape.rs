//! Where the events go: the sink of one server, and the clock they are
//! stamped with.

use crate::capture::{Clock, Known, Sink, pace::Pace};
use std::{
    cell::{Cell, RefCell},
    time::Instant,
};
use yebisu_recall::model::{Event, Moment, TerminalUid};

/// A clock that steps back by less is taken to be corrected, not wrong.
const STEP: u64 = 1000;

pub struct Tape {
    sink: Box<dyn Sink>,
    clock: Clock,
    /// The moments given out: they never step back.
    pace: RefCell<Pace>,
    /// How often the wall clock stepped back, and to when.
    steps: Cell<(u64, Moment)>,
    /// Whether the clock is behind the latest moment already.
    behind: Cell<bool>,
    kept: u64,
    refused: u64,
}

impl Tape {
    pub fn new(sink: Box<dyn Sink>, clock: Clock) -> Self {
        Self {
            sink,
            clock,
            pace: RefCell::default(),
            steps: Cell::default(),
            behind: Cell::default(),
            kept: 0,
            refused: 0,
        }
    }

    pub fn now(&self) -> Moment {
        let wall = (self.clock)();
        let at = self.pace.borrow_mut().at(wall, Instant::now());
        let behind = at.since(wall) > STEP;
        if behind && !self.behind.get() {
            self.steps.set((self.steps.get().0 + 1, wall));
        }
        self.behind.set(behind);
        at
    }

    /// The number of times the clock stepped back, and the moment it showed
    /// after the last one.
    pub fn steps(&self) -> (u64, Moment) {
        self.steps.get()
    }

    /// Events kept, and events the sink refused.
    pub fn counts(&self) -> (u64, u64) {
        (self.kept, self.refused)
    }

    /// `Err` when the sink cannot say.
    pub fn known(&mut self, uid: TerminalUid) -> crate::Result<Option<Known>> {
        let known = self.sink.known(uid)?;
        if let Some(known) = &known {
            let (wall, last) = ((self.clock)(), known.last.at);
            let mut pace = self.pace.borrow_mut();
            pace.go_on_from(last, wall, Instant::now());
        }
        Ok(known)
    }

    /// Whether the event was kept. If not, the rest of the pane's events have
    /// to wait until it is taken up again with a gap.
    pub fn write(&mut self, uid: TerminalUid, at: Moment, event: Event) -> bool {
        let kept = self.sink.append(uid, at, event).is_ok();
        *(if kept {
            &mut self.kept
        } else {
            &mut self.refused
        }) += 1;
        kept
    }

    /// Everything the terminal showed before `until` is in the events so far.
    pub fn heard(&mut self, uid: TerminalUid, until: Moment) {
        self.sink.heard(uid, until);
    }

    pub fn ended(&mut self, uid: TerminalUid) {
        if self.sink.ended(uid).is_err() {
            self.refused += 1;
        }
    }
}

#[cfg(test)]
#[path = "tape_tests.rs"]
mod tests;
