//! Takes a page of every row before the emulator forgets it, once.

use super::page::{self, Page, fingerprint, is_dense};
use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::Line,
    term::cell::{Cell, Flags},
};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;
use yebisu_recall::tap::{Observer, Op, origin};

/// Rows and bytes after which rows that scrolled away become a page.
const PAGE_ROWS: usize = 256;
const PAGE_BYTES: usize = 32 << 10;
/// Rows taken along on each side while they could belong to the same value.
const MAX_REACH: i32 = 100;
/// Bytes of pages waiting for the rules, above which only the nearest rows are
/// taken along: a program can ask for a page with every few bytes.
const BUSY: usize = 1 << 20;
const SEEN: usize = 1 << 11;

#[derive(Default)]
pub(super) struct Watch {
    /// What to add to the emulator's offsets.
    base: u64,
    /// Rows that scrolled away, in order, with the end of the page before.
    scrolled: Page,
    /// How many of them were judged before.
    judged: usize,
    /// With them, whether they were on the screen when they were taken.
    ready: Vec<(Page, bool)>,
    ready_bytes: usize,
    /// Fingerprints of rows that were judged with their neighbours.
    seen: Vec<u64>,
    /// Colours change so often that blanks can be a picture.
    pub blanks: bool,
    /// The alternate screen shows; it has no rows above it.
    alternate: bool,
}

fn cells(grid: &Grid<Cell>, line: i32) -> &[Cell] {
    &grid[Line(line)][..]
}

fn dense(grid: &Grid<Cell>, line: i32) -> bool {
    is_dense(
        cells(grid, line)
            .iter()
            .filter(|cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
            .map(|cell| cell.c),
    )
}

impl Watch {
    /// The screen is drawn anew: nothing that scrolled away is next to it.
    pub fn restart(&mut self, base: u64) {
        self.base = base;
        self.turn();
        self.scrolled = Page::default();
        self.judged = 0;
        self.alternate = false;
    }

    /// `tail` lies above the first row.
    pub fn go_on_from(&mut self, tail: Page) {
        self.judged = tail.rows.len();
        self.scrolled = tail;
    }

    /// The last rows down to the cursor, as far as what follows can belong to
    /// them.
    pub fn last_rows(&self, grid: &Grid<Cell>) -> Page {
        let last = grid.cursor.point.line.0;
        self.take(0..last, grid).tail()
    }

    fn is_seen(&mut self, mark: u64) -> bool {
        if self.seen.is_empty() {
            self.seen.resize(SEEN, 0);
        }
        let slot = &mut self.seen[mark as usize % SEEN];
        std::mem::replace(slot, mark) == mark
    }

    /// Whether `line` shows something that was not judged yet, drawn by a byte
    /// from `since` on. From now on it counts as judged.
    fn is_fresh(&mut self, line: i32, grid: &Grid<Cell>, since: u64) -> bool {
        fingerprint(cells(grid, line), self.blanks)
            .is_some_and(|(mark, newest)| newest + self.base >= since && !self.is_seen(mark))
    }

    /// The same without counting it as judged.
    fn looks_fresh(&self, line: i32, grid: &Grid<Cell>) -> bool {
        fingerprint(cells(grid, line), self.blanks)
            .is_some_and(|(mark, _)| self.seen.get(mark as usize % SEEN) != Some(&mark))
    }

    /// `rows` and those around them that can share a value with them.
    fn reach(&self, rows: Range<i32>, grid: &Grid<Cell>) -> Range<i32> {
        let last = grid.screen_lines() as i32;
        let limit = if self.ready_bytes > BUSY {
            1
        } else {
            MAX_REACH
        };
        let (mut top, mut bottom) = (rows.start, rows.end);
        // One row more than those that surely belong together.
        while top > 0 && rows.start - top < limit {
            top -= 1;
            if !(page::wraps(cells(grid, top)) || dense(grid, top)) {
                break;
            }
        }
        while bottom < last && bottom - rows.end < limit {
            bottom += 1;
            let ends = !page::wraps(cells(grid, bottom - 1)) && !dense(grid, bottom - 1);
            if ends {
                break;
            }
        }
        top..bottom
    }

    /// Counts the rows of a page as judged whose neighbours are on it too.
    fn judged_within(&mut self, reach: &Range<i32>, grid: &Grid<Cell>) {
        let first = if reach.start > 0 { reach.start + 1 } else { 0 };
        let bottom = reach.end >= grid.screen_lines() as i32;
        let last = if bottom { reach.end } else { reach.end - 1 };
        for line in first..last {
            self.is_fresh(line, grid, 0);
        }
    }

    fn take(&self, rows: Range<i32>, grid: &Grid<Cell>) -> Page {
        let mut page = Page::with_room(rows.len());
        if rows.start == 0 && !self.alternate && !self.scrolled.rows.is_empty() {
            page = self.scrolled.tail();
        }
        page.full_screen = self.alternate;
        for line in rows {
            page.push_row(cells(grid, line), self.base, self.blanks);
        }
        page
    }

    fn keep(&mut self, page: Page, drawn: bool) {
        self.ready_bytes += page.weight();
        self.ready.push((page, drawn));
    }

    /// Makes a page of what scrolled away, and begins the next one with the
    /// rows that can go on.
    fn turn(&mut self) {
        if self.scrolled.rows.len() > self.judged {
            let tail = self.scrolled.tail();
            self.judged = tail.rows.len();
            let mut page = std::mem::replace(&mut self.scrolled, tail);
            page.goes_on = true;
            self.keep(page, false);
        }
    }

    /// The pages that were taken since the last call.
    pub fn ready(&mut self) -> Vec<(Page, bool)> {
        self.ready_bytes = 0;
        std::mem::take(&mut self.ready)
    }

    /// Takes everything that is not judged yet, on the screen too. Bytes
    /// before `since` are gone; rows made of them do not matter.
    pub fn settle(&mut self, grid: &Grid<Cell>, since: u64) {
        self.turn();
        let rows = grid.screen_lines() as i32;
        let mut line = 0;
        while line < rows {
            if self.is_fresh(line, grid, since) {
                let mut end = line + 1;
                // Rows drawn together are judged together.
                while end < rows && self.is_fresh(end, grid, since) {
                    end += 1;
                }
                let reach = self.reach(line..end, grid);
                self.judged_within(&reach, grid);
                let page = self.take(reach, grid);
                self.keep(page, true);
                line = end;
            }
            line += 1;
        }
    }

    /// The oldest waiting byte that a visible row, or one that can still go
    /// on, was drawn with.
    pub fn oldest_shown(&self, grid: &Grid<Cell>, since: u64) -> u64 {
        let mut oldest = if self.scrolled.newest > since {
            self.scrolled.oldest.max(since)
        } else {
            u64::MAX
        };
        for line in 0..grid.screen_lines() as i32 {
            for cell in cells(grid, line) {
                if let Some(origin) = origin(cell) {
                    let origin = origin + self.base;
                    if origin >= since {
                        oldest = oldest.min(origin);
                    }
                }
            }
        }
        oldest
    }

    /// The rows of the screen that have waiting bytes, as one page, and the
    /// number of rows before the first one of the screen.
    pub fn picture(&self, grid: &Grid<Cell>, since: u64) -> Option<(Page, Range<i32>)> {
        let waits = |line: &i32| {
            fingerprint(cells(grid, *line), false)
                .is_some_and(|(_, newest)| newest + self.base >= since)
        };
        let rows = grid.screen_lines() as i32;
        let first = (0..rows).find(waits)?;
        let last = (first..rows).rev().find(waits)?;
        let mut from = first;
        while from > 0 && page::wraps(cells(grid, from - 1)) {
            from -= 1;
        }
        let mut page = Page::default();
        for line in from..last + 1 {
            page.push_row(cells(grid, line), self.base, self.blanks);
        }
        Some((page, from..last + 1))
    }
}

/// Where in the text of a picture of `rows` the cursor stands, if everything
/// before it was printed.
pub(super) fn cursor_in(page: &Page, rows: &Range<i32>, grid: &Grid<Cell>) -> Option<usize> {
    let point = grid.cursor.point;
    let line = point.line.0;
    if !rows.contains(&line) {
        return None;
    }
    let row = page.rows.get((line - rows.start) as usize)?;
    let column = point.column.0 + usize::from(grid.cursor.input_needs_wrap);
    let mut at = row.start;
    let mut columns = 0;
    for character in page.text[row.range()].chars() {
        if columns >= column {
            break;
        }
        columns += character.width().unwrap_or(0);
        at += character.len_utf8();
    }
    (columns == column).then_some(at)
}

impl Observer for Watch {
    const OVERWRITE: bool = true;

    fn before(&mut self, op: Op, rows: Range<i32>, grid: &Grid<Cell>) {
        match op {
            // This emulator keeps no history; every row was taken as it left.
            Op::ClearSaved => return,
            Op::Scrollback => {
                for line in rows {
                    self.scrolled
                        .push_row(cells(grid, line), self.base, self.blanks);
                }
                let fresh = self.scrolled.rows.len() - self.judged;
                if fresh >= PAGE_ROWS || self.scrolled.text.len() >= PAGE_BYTES {
                    self.turn();
                }
                return;
            }
            _ => {}
        }
        let rows = rows.start.max(0)..rows.end.min(grid.screen_lines() as i32);
        let mut fresh = false;
        for line in rows.clone() {
            fresh |= self.is_fresh(line, grid, 0);
        }
        // A row that was judged takes its meaning along: what goes on from it
        // in the next one has to be judged while both are here.
        let reach = self.reach(rows, grid);
        if fresh || reach.clone().any(|line| self.looks_fresh(line, grid)) {
            self.judged_within(&reach, grid);
            let page = self.take(reach, grid);
            self.keep(page, true);
        }
        match op {
            Op::AltEnter => self.alternate = true,
            Op::AltLeave | Op::Reset => self.alternate = false,
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
