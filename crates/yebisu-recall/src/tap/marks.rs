//! Which rows of the screen changed. Whoever keeps something it found out about
//! a row needs to know whether that still holds, and where the row went.

use std::ops::Range;

/// Stands for what a row of the screen shows: while two marks are equal, so is
/// the content. It moves with its row when the screen scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mark {
    /// Below the number of rows, and of no other row now: a place to keep
    /// something in.
    pub place: usize,
    version: u64,
}

/// The marks of all rows. Too many changes are harmless, one too few is not:
/// everything that is not known to leave a row alone changes it.
#[derive(Debug, Default)]
pub struct Marks {
    /// The place of each row, from the top.
    order: Vec<u16>,
    /// The version of what each place has.
    versions: Vec<u64>,
    last: u64,
    /// How far each place was printed on since it was blank, at most.
    printed: Vec<u16>,
}

impl Marks {
    /// The mark of a row of the screen.
    pub fn of(&self, line: i32) -> Option<Mark> {
        let place = usize::from(*self.order.get(usize::try_from(line).ok()?)?);
        Some(Mark {
            place,
            version: *self.versions.get(place)?,
        })
    }

    /// The columns of a row outside which it is blank: nothing was printed
    /// there. Most rows are much shorter than the screen is wide.
    pub fn printed(&self, line: i32) -> usize {
        let place = self.of(line).map(|mark| mark.place);
        let printed = place.and_then(|place| self.printed.get(place));
        printed.map_or(usize::MAX, |printed| usize::from(*printed))
    }

    /// Everything is new, on a screen of `rows` rows that may show anything.
    pub(super) fn renew(&mut self, rows: usize) {
        // There are at most `MAX_SIDE` rows.
        self.order = (0..rows as u16).collect();
        self.versions.resize(rows, 0);
        self.printed.resize(rows, 0);
        self.change(0..rows as i32);
    }

    /// These rows are about to change; whatever does it says how.
    pub(super) fn renumber(&mut self, rows: Range<i32>) {
        self.each(rows, |printed| printed);
    }

    /// Anything may be on these rows now.
    pub(super) fn change(&mut self, rows: Range<i32>) {
        self.each(rows, |_| u16::MAX);
    }

    /// Something was printed on a row, all of it before column `end`.
    pub(super) fn print(&mut self, line: i32, end: usize) {
        let end = u16::try_from(end).unwrap_or(u16::MAX);
        self.each(line..line + 1, |printed| printed.max(end));
    }

    /// Everything from column `start` on was erased.
    pub(super) fn erase(&mut self, rows: Range<i32>, start: usize) {
        let start = u16::try_from(start).unwrap_or(u16::MAX);
        self.each(rows, |printed| printed.min(start));
    }

    fn each(&mut self, rows: Range<i32>, printed: impl Fn(u16) -> u16) {
        let last = self.order.len();
        let rows = (rows.start.max(0) as usize).min(last)..(rows.end.max(0) as usize).min(last);
        for place in self.order.get(rows).unwrap_or_default() {
            let place = usize::from(*place);
            self.last += 1;
            self.versions[place] = self.last;
            self.printed[place] = printed(self.printed[place]);
        }
    }

    /// `count` rows leave `rows` at the top, and as many new ones come in below.
    pub(super) fn up(&mut self, rows: Range<i32>, count: i32) {
        if let Some((order, count)) = self.moved(&rows, count) {
            order.rotate_left(count);
        }
        self.erase(rows.end - count..rows.end, 0);
    }

    /// The other way.
    pub(super) fn down(&mut self, rows: Range<i32>, count: i32) {
        if let Some((order, count)) = self.moved(&rows, count) {
            order.rotate_right(count);
        }
        self.erase(rows.start..rows.start + count, 0);
    }

    fn moved(&mut self, rows: &Range<i32>, count: i32) -> Option<(&mut [u16], usize)> {
        let start = usize::try_from(rows.start).ok()?;
        let end = usize::try_from(rows.end).ok()?;
        let count = usize::try_from(count).ok()?;
        let order = self.order.get_mut(start..end)?;
        (count <= order.len()).then_some((order, count))
    }
}
