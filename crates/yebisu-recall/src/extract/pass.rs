//! Rows caught in the moment before the screen loses them.

use super::{
    row::{Prints, Row},
    sheet::Shown,
};
use crate::{
    model::Place,
    tap::{Observer, Op},
};
use alacritty_terminal::{grid::Grid, index::Line, term::cell::Cell};
use std::{ops::Range, sync::Arc};

/// Rows and bytes of text caught between two looks. A piece of output that
/// ends a long update can scroll tens of thousands of rows; more than this is
/// a program that fills screens to waste memory.
pub(super) const MAX_ROWS: usize = 1 << 16;
pub(super) const MAX_BYTES: usize = 16 << 20;
/// Rows of screens that were erased before a look saw them.
pub(super) const MAX_LOST: usize = 4096;

/// A row that left the screen, and the last known moment it was there.
#[derive(Clone)]
pub(super) struct Passed {
    pub row: Row,
    pub place: Place,
    /// It came and went with the bytes of that place, whose screen is without it.
    pub flashed: bool,
}

impl Passed {
    fn came_and_went(&mut self, during: Place) {
        (self.place, self.flashed) = (during, true);
    }

    pub fn shown(self) -> Shown {
        Shown {
            until: Some(self.place.at),
            flashed: self.flashed,
            ..Shown::new(Arc::new(self.row), self.place, self.place.at)
        }
    }
}

/// What happened to a screen between two looks at it.
pub(super) struct Passing {
    prints: Prints,
    /// Rows that left through the top, in order; the screen's first row
    /// follows the last of them.
    pub passed: Vec<Passed>,
    /// Rows that went another way, in groups that stood together.
    pub lost: Vec<Vec<Passed>>,
    /// When everything was cleared, by the number of rows passed until then:
    /// what comes next may be the same text again.
    pub clears: Vec<usize>,
    /// The program switched between its two screens, or the size changed: the
    /// first row has no longer the last passed one above it.
    pub torn: bool,
    /// The states before and after the bytes that are now being applied.
    pub before: Place,
    pub during: Place,
    /// Rows from the top that were finished before these bytes.
    pub finished: usize,
    /// The row with the cursor before these bytes: they may go on with it.
    pub open: Option<u64>,
    /// A look saw the state before the bytes.
    pub seen: bool,
    bytes: usize,
}

impl Passing {
    pub fn new(prints: Prints, start: Place) -> Self {
        Self {
            prints,
            passed: Vec::new(),
            lost: Vec::new(),
            clears: Vec::new(),
            torn: false,
            before: start,
            during: start,
            finished: 0,
            open: None,
            seen: false,
            bytes: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.passed.is_empty() && self.lost.is_empty() && self.clears.is_empty() && !self.torn
    }

    /// Starts over after a look; the caught rows were taken.
    pub fn reset(&mut self) {
        self.passed.clear();
        self.lost.clear();
        self.clears.clear();
        self.torn = false;
        self.bytes = 0;
    }

    /// Clears that follow each other are one.
    fn clear(&mut self) {
        if self.clears.last() != Some(&self.passed.len()) {
            self.clears.push(self.passed.len());
        }
    }

    /// Only what is above `rows` is still as it was.
    fn disturb(&mut self, rows: &Range<i32>) {
        let first = usize::try_from(rows.start).unwrap_or(0);
        self.finished = self.finished.min(first);
    }

    /// Whether this is the row with the cursor as it was before the bytes.
    fn is_open(&mut self, row: &Row) -> bool {
        self.open.take_if(|open| *open == row.print).is_some()
    }

    fn read(&mut self, line: i32, grid: &Grid<Cell>) -> Option<Passed> {
        let row = Row::read(&grid[Line(line)][..], &self.prints);
        self.bytes += row.text.len() + row.folded.len();
        (self.bytes <= MAX_BYTES).then_some(Passed {
            row,
            place: self.before,
            flashed: false,
        })
    }

    fn lose(&mut self, rows: Range<i32>, grid: &Grid<Cell>) {
        let finished = self.finished;
        self.disturb(&rows);
        if self.lost.iter().map(Vec::len).sum::<usize>() >= MAX_LOST {
            return;
        }
        let mut group: Vec<Passed> = Vec::with_capacity(rows.len());
        for line in rows {
            let Some(mut passed) = self.read(line, grid) else {
                break;
            };
            let is_new = usize::try_from(line).is_ok_and(|line| line >= finished);
            if is_new && !self.is_open(&passed.row) {
                passed.came_and_went(self.during);
            } else if self.seen {
                // The look that saw it answers for it.
                passed.row = Row::default();
            }
            group.push(passed);
        }
        if group.iter().any(|passed| !passed.row.is_blank()) {
            self.lost.push(group);
        }
    }
}

impl Observer for Passing {
    fn before(&mut self, op: Op, rows: Range<i32>, grid: &Grid<Cell>) {
        match op {
            Op::Scrollback | Op::ScrollLost | Op::DeleteLines if rows.start == 0 => {
                for line in rows {
                    if self.passed.len() >= MAX_ROWS {
                        return;
                    }
                    let Some(mut passed) = self.read(line, grid) else {
                        return;
                    };
                    if self.finished == 0 && !self.is_open(&passed.row) {
                        passed.came_and_went(self.during);
                    }
                    self.passed.push(passed);
                    self.finished = self.finished.saturating_sub(1);
                }
            }
            Op::ScrollLost | Op::DeleteLines | Op::InsertLines => self.lose(rows, grid),
            Op::ClearAll | Op::Reset => {
                self.clear();
                self.lose(rows, grid);
            }
            Op::ClearBelow if rows.start == 0 => {
                self.clear();
                self.lose(rows, grid);
            }
            Op::AltEnter | Op::AltLeave => {
                self.clear();
                self.torn = true;
                self.lose(rows, grid);
            }
            Op::ClearSaved | Op::Resize => {
                self.clear();
                self.torn = true;
                self.finished = 0;
            }
            // The row is changed in place. What it said was seen by the last
            // look, or stood too shortly to be read.
            _ => self.disturb(&rows),
        }
    }
}
