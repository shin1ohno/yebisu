//! Takes a page of every row before the emulator forgets it, once.

use super::{
    clean::{self, Question},
    page::{NOWHERE, Page, mix},
    sight::{Sight, Sights},
};
use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::Line,
    term::cell::Cell,
};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;
use yebisu_recall::tap::{Marks, Observer, Op, origin};

/// Rows and bytes after which rows that scrolled away become a page.
const PAGE_ROWS: usize = 256;
const PAGE_BYTES: usize = 32 << 10;
/// Rows taken along on each side while they could belong to the same value.
const MAX_REACH: i32 = 100;
/// Bytes of pages made since the last look at the screen, above which only the
/// nearest rows are taken along: this much, and this many times the output. A
/// program can ask for a page of the whole screen with every few bytes. Of the
/// rows that are lost then, only those that were not judged yet are taken, too.
const BUSY: usize = 256 << 10;
const BUSY_TIMES: usize = 8;
const SEEN: usize = 1 << 11;
/// Bytes of pages kept for their memory.
const MAX_SPARE: usize = 256 << 10;
/// Blank rows that do not part a label from its value, or the first line of a
/// key from the next.
const BLANKS: i32 = 2;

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
    /// Pages that nobody needs any more, for their memory.
    spare: Vec<Page>,
    /// Bytes they have room for.
    spare_bytes: usize,
    /// Bytes of pages made, and of output read, since the last look.
    made: usize,
    pub fed: usize,
    /// Fingerprints of rows that were judged with their neighbours.
    seen: Vec<u64>,
    /// The rows as they were last looked at.
    sights: Sights,
    /// Colours change so often that blanks can be a picture.
    pub blanks: bool,
    /// The alternate screen shows; it has no rows above it.
    alternate: bool,
}

/// The screen as it is now.
#[derive(Clone, Copy)]
pub(super) struct Screen<'a> {
    pub grid: &'a Grid<Cell>,
    pub marks: &'a Marks,
}

impl Screen<'_> {
    fn rows(&self) -> i32 {
        self.grid.screen_lines() as i32
    }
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

    /// Forgets what can be found out again.
    pub fn rest(&mut self) {
        self.sights = Sights::default();
        self.spare = Vec::new();
        self.spare_bytes = 0;
    }

    /// Takes a page back that is not needed any more.
    pub fn recycle(&mut self, page: Page) {
        let room = page.room();
        if self.spare_bytes + room <= MAX_SPARE {
            self.spare_bytes += room;
            self.spare.push(page.emptied());
        }
    }

    /// The last rows down to the cursor, as far as what follows can belong to
    /// them.
    pub fn last_rows(&mut self, screen: Screen<'_>) -> Page {
        let last = screen.grid.cursor.point.line.0;
        self.take(0..last, screen).tail()
    }

    /// The line that the cursor stands in, and what belongs to it.
    pub fn line_here(&mut self, screen: Screen<'_>) -> Page {
        let line = screen.grid.cursor.point.line.0;
        self.take(0..line + 1, screen).tail()
    }

    fn row(&mut self, line: i32, screen: Screen<'_>) -> &Sight {
        self.sights.at(line, screen.grid, screen.marks, self.blanks)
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
    fn is_fresh(&mut self, line: i32, screen: Screen<'_>, since: u64) -> bool {
        let base = self.base;
        self.row(line, screen)
            .fingerprint
            .is_some_and(|(mark, newest)| newest + base >= since && !self.is_seen(mark))
    }

    /// The same without counting it as judged.
    fn looks_fresh(&mut self, line: i32, screen: Screen<'_>) -> bool {
        self.row(line, screen)
            .fingerprint
            .is_some_and(|(mark, _)| self.seen.get(mark as usize % SEEN) != Some(&mark))
    }

    /// Every few bytes ask for many rows.
    pub fn is_busy(&self) -> bool {
        self.made > BUSY + BUSY_TIMES * self.fed
    }

    /// Bytes of pages that nobody has judged yet.
    pub fn weight(&self) -> usize {
        self.ready_bytes
    }

    /// `rows` and those around them that can share a value with them.
    fn reach(&mut self, rows: Range<i32>, screen: Screen<'_>) -> Range<i32> {
        let last = screen.rows();
        let limit = if self.is_busy() { 1 } else { MAX_REACH };
        let (mut top, mut bottom) = (rows.start, rows.end);
        // One row more than those that surely belong together.
        let mut blanks = 0;
        while top > 0 && rows.start - top < limit {
            top -= 1;
            let row = self.row(top, screen);
            if blanks < BLANKS && row.is_empty {
                blanks += 1;
            } else if !(row.wraps || row.is_dense) {
                break;
            }
        }
        while bottom < last && bottom - rows.end < limit {
            bottom += 1;
            let row = self.row(bottom - 1, screen);
            if !row.wraps && !row.is_dense {
                break;
            }
        }
        top..bottom
    }

    /// Counts the rows of a page as judged whose neighbours are on it too.
    fn judged_within(&mut self, reach: &Range<i32>, screen: Screen<'_>) {
        let first = if reach.start > 0 { reach.start + 1 } else { 0 };
        let bottom = reach.end >= screen.rows();
        let last = if bottom { reach.end } else { reach.end - 1 };
        for line in first..last {
            self.is_fresh(line, screen, 0);
        }
    }

    fn take(&mut self, rows: Range<i32>, screen: Screen<'_>) -> Page {
        let mut page = if rows.start == 0 && !self.alternate && !self.scrolled.rows.is_empty() {
            // Whole also while every few bytes ask for it: a private key can have begun
            // there.
            self.scrolled.tail()
        } else {
            let page = self.spare.pop().unwrap_or_default();
            self.spare_bytes -= page.room();
            page
        };
        page.full_screen = self.alternate;
        let base = self.base;
        let mut room = (rows.len(), 0, 0);
        for line in rows.clone() {
            let row = self.row(line, screen);
            room = (room.0, room.1 + row.runs.len(), room.2 + row.text.len());
        }
        page.reserve(room);
        for line in rows {
            page.push_row(self.row(line, screen), base);
        }
        page
    }

    /// Takes `rows` before they are lost, if anything around them is new.
    fn before_loss(&mut self, rows: Range<i32>, screen: Screen<'_>) {
        if self.is_busy() {
            let reach = self.reach(rows, screen);
            self.take_fresh(reach, screen, 0);
            return;
        }
        let mut fresh = false;
        for line in rows.clone() {
            fresh |= self.is_fresh(line, screen, 0);
        }
        // A row that was judged takes its meaning along: what goes on from it
        // in the next one has to be judged while both are here.
        let reach = self.reach(rows, screen);
        if fresh || reach.clone().any(|line| self.looks_fresh(line, screen)) {
            self.judged_within(&reach, screen);
            let page = self.take(reach, screen);
            self.keep(page, true);
        }
    }

    fn keep(&mut self, page: Page, drawn: bool) {
        self.made += page.weight();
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
    pub fn settle(&mut self, screen: Screen<'_>, since: u64) {
        (self.made, self.fed) = (0, 0);
        self.turn();
        self.take_fresh(0..screen.rows(), screen, since);
    }

    /// Takes those of `rows` that were not judged yet and were drawn by a byte
    /// from `since` on, with their neighbours.
    fn take_fresh(&mut self, rows: Range<i32>, screen: Screen<'_>, since: u64) {
        let mut line = rows.start;
        while line < rows.end {
            if self.is_fresh(line, screen, since) {
                let mut end = line + 1;
                // Rows drawn together are judged together, blank ones between
                // them too.
                loop {
                    let mut next = end;
                    while next < rows.end.min(end + BLANKS) && self.row(next, screen).is_empty {
                        next += 1;
                    }
                    if next >= rows.end || !self.is_fresh(next, screen, since) {
                        break;
                    }
                    end = next + 1;
                }
                let reach = self.reach(line..end, screen);
                self.judged_within(&reach, screen);
                let page = self.take(reach, screen);
                self.keep(page, true);
                line = end;
            }
            line += 1;
        }
    }

    /// The oldest waiting byte that a visible row, or one that can still go
    /// on, was drawn with.
    pub fn oldest_shown(&self, screen: Screen<'_>, since: u64) -> u64 {
        let mut oldest = if self.scrolled.newest > since {
            self.scrolled.oldest.max(since)
        } else {
            u64::MAX
        };
        for line in 0..screen.rows() {
            for cell in &screen.grid[Line(line)][..] {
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

    /// The rows of the screen from the first to the last one that has waiting
    /// bytes, whole lines.
    pub fn waiting_rows(&mut self, screen: Screen<'_>, since: u64) -> Option<Range<i32>> {
        let base = self.base;
        let mut waits = |line: &i32| {
            let newest = self.row(*line, screen).newest_ink;
            newest.is_some_and(|newest| newest + base >= since)
        };
        let rows = screen.rows();
        let first = (0..rows).find(&mut waits)?;
        let last = (first..rows).rev().find(waits)?;
        let mut from = first;
        while from > 0 && self.row(from - 1, screen).wraps {
            from -= 1;
        }
        Some(from..last + 1)
    }

    /// Whether the line above `line`, which the terminal broke there, goes on in it; and
    /// whether that is only one of two ways to read them, as [`Page::read_apart`] has it.
    fn goes_on_in(&mut self, line: i32, screen: Screen<'_>) -> (bool, bool) {
        let row = self.row(line, screen);
        let (empty, first) = (row.text.is_empty(), row.first_origin());
        let next = self.row(line - 1, screen).next_origin();
        (!empty, !empty && (next == NOWHERE || first != next))
    }

    /// Stands for everything that [`judge::unfinished`](super::judge::unfinished)
    /// sees of each line in `rows`, read in the way that `apart` says; and whether there
    /// are two.
    pub fn open_keys(
        &mut self,
        rows: Range<i32>,
        screen: Screen<'_>,
        apart: bool,
    ) -> (Vec<u64>, bool) {
        let mut has_apart = false;
        let cursor = &screen.grid.cursor;
        let point = cursor.point;
        let column = point.column.0 as u64 + 1 + u64::from(cursor.input_needs_wrap);
        // At the start of a row the cursor stands right behind the row above.
        let mut typed = point.line.0;
        if column == 1 && rows.contains(&typed) {
            typed -= 1;
            while rows.contains(&typed) && self.row(typed, screen).text.is_empty() {
                typed -= 1;
            }
        }
        let mut keys = Vec::with_capacity(rows.len());
        let mut line = (0, 0);
        for at in rows.clone() {
            let row = self.row(at, screen);
            let (mut wraps, bar) = (row.wraps, row.has_bar);
            line.0 = mix(line.0, row.hash);
            if wraps && rows.contains(&(at + 1)) {
                let (goes_on, two_ways) = self.goes_on_in(at + 1, screen);
                wraps = goes_on && !(apart && two_ways);
                has_apart |= two_ways;
            }
            line.1 = mix(line.1, u64::from(wraps));
            // Each of these is another number than the others can be: 0 and 1 say
            // whether a row goes on.
            if point.line.0 == at {
                line.1 = mix(line.1, 1 + column);
            } else if typed == at {
                line.1 = mix(line.1, u64::MAX);
            }
            if bar {
                // Whether it is a frame the rows next to it tell.
                for near in [at - 1, at + 1] {
                    let near = rows.contains(&near).then(|| self.row(near, screen).hash);
                    line.1 = mix(line.1, near.unwrap_or(u64::MAX - 1));
                }
            }
            if !wraps {
                keys.push(clean::key(Question::Open, line.0, line.1));
                line = (0, 0);
            }
        }
        if line != (0, 0) {
            keys.push(clean::key(Question::Open, line.0, line.1));
        }
        (keys, has_apart)
    }

    /// `rows` of the screen and nothing else.
    pub fn picture(&mut self, rows: Range<i32>, screen: Screen<'_>) -> Page {
        let mut page = Page::default();
        let base = self.base;
        for line in rows {
            page.push_row(self.row(line, screen), base);
        }
        page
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
    const MARKS: bool = true;

    fn before(&mut self, _: Op, _: Range<i32>, _: &Grid<Cell>) {}

    fn before_marked(&mut self, op: Op, rows: Range<i32>, grid: &Grid<Cell>, marks: &Marks) {
        let screen = Screen { grid, marks };
        match op {
            // This emulator keeps no history; every row was taken as it left.
            Op::ClearSaved => return,
            Op::Scrollback => {
                let base = self.base;
                for line in rows {
                    let row = self.sights.at(line, grid, marks, self.blanks);
                    self.scrolled.push_row(row, base);
                }
                let fresh = self.scrolled.rows.len() - self.judged;
                if fresh >= PAGE_ROWS || self.scrolled.text.len() >= PAGE_BYTES {
                    self.turn();
                }
                return;
            }
            _ => {}
        }
        let rows = rows.start.max(0)..rows.end.min(screen.rows());
        self.before_loss(rows, screen);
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
