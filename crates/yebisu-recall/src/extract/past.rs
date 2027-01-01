//! What was written so far, as search will see it, to tell a redraw from news.
//!
//! The folded text of written rows lies in one buffer. Rows that search joins
//! touch each other; between all others is a line break, which folded text
//! never contains. A redraw is found wherever its words stand together, also
//! when a new width breaks them into other rows.

use super::{
    chain::Link,
    row::{Prints, Row},
};
use crate::model::Moment;
use std::collections::HashMap;

/// Folded text and rows kept for comparison: several times the history that
/// herdr-core replays, in at most about 4 MiB of memory for each terminal.
pub(super) const KEEP: usize = 512 << 10;
pub(super) const KEEP_ROWS: usize = 16 << 10;
/// Letters that rows are looked up by.
const SEED: usize = 8;
/// Rows with the same beginning that are compared before giving up.
const TRIES: usize = 48;
const NONE: u32 = u32::MAX;

/// Where a row begins in the buffer.
struct Mark {
    at: u64,
    /// The mark before it with the same beginning.
    older: u32,
    link: Link,
    words: u64,
    /// It repeats a written row to keep neighbours together.
    copy: bool,
    /// Its place does not show it: it came and went between two looks.
    flashed: bool,
}

/// What is known of all rows that say the same.
struct Known {
    /// The newest one.
    mark: u32,
    /// How many were written.
    times: u32,
    /// When one was last on the screen, as far as it left.
    seen: Moment,
}

pub(super) struct Past {
    prints: Prints,
    text: Vec<u8>,
    /// Bytes dropped from the front.
    dropped: u64,
    marks: Vec<Mark>,
    rows: HashMap<u64, Known>,
    /// Rows by their first letters: the newest mark of each.
    seeds: HashMap<u64, u32>,
    /// The row at the end of the buffer.
    last: Option<Link>,
}

/// Where a covered row ends, so that the next one is looked for there first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Found {
    pub end: u64,
    pub link: Option<Link>,
    /// Its place does not show it.
    pub flashed: bool,
}

/// How a row comes to be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    /// A look saw it at its place.
    Stood,
    /// It came and went between two looks.
    Flashed,
    /// Once more, to keep neighbours together.
    Copied,
}

/// A row and the words before and behind it that search may join to it.
#[derive(Clone, Copy)]
pub(super) struct Words<'a> {
    pub before: &'a str,
    pub row: &'a str,
    pub behind: &'a str,
    /// The text ends with this row. `case 1` is not a redraw of `case 12`,
    /// though its words are there; a row that goes on may be wrapped anew.
    pub ends: bool,
}

impl Past {
    pub fn new(prints: Prints) -> Self {
        Self {
            prints,
            text: Vec::new(),
            dropped: 0,
            marks: Vec::new(),
            rows: HashMap::new(),
            seeds: HashMap::new(),
            last: None,
        }
    }

    /// Adds a row that was written, last seen at `seen`. `above` is the row it
    /// continues, with its text.
    pub fn add(
        &mut self,
        row: &Row,
        link: Link,
        above: Option<(Link, &str)>,
        seen: Moment,
        how: Seen,
    ) {
        let copy = how == Seen::Copied;
        match above {
            Some((above, _)) if self.last == Some(above) => {}
            Some((_, words)) => {
                self.text.push(b'\n');
                self.text.extend_from_slice(words.as_bytes());
            }
            None => self.text.push(b'\n'),
        }
        let at = self.dropped + self.text.len() as u64;
        let bytes = row.folded.as_bytes();
        self.text.extend_from_slice(bytes);
        self.last = Some(link);
        let mark = u32::try_from(self.marks.len()).unwrap_or(NONE);
        let words = row.words;
        let known = self.rows.entry(words).or_insert(Known {
            mark,
            times: 0,
            seen,
        });
        known.mark = mark;
        known.times = known.times.saturating_add(u32::from(!copy));
        known.seen = known.seen.max(seen);
        let older = self.seeds.insert(self.seed(bytes), mark).unwrap_or(NONE);
        self.marks.push(Mark {
            at,
            older,
            link,
            words,
            copy,
            flashed: how == Seen::Flashed,
        });
        if self.text.len() > 2 * KEEP || self.marks.len() > 2 * KEEP_ROWS {
            self.shrink();
        }
    }

    /// How many rows that say this were written.
    pub fn times(&self, words: u64) -> u32 {
        self.rows.get(&words).map_or(0, |known| known.times)
    }

    /// When a written row that says this left the screen last.
    pub fn seen(&self, words: u64) -> Option<Moment> {
        self.rows.get(&words).map(|known| known.seen)
    }

    /// A row that says this was on the screen until `at`.
    pub fn saw(&mut self, words: u64, at: Moment) {
        if let Some(known) = self.rows.get_mut(&words) {
            known.seen = known.seen.max(at);
        }
    }

    /// Whether a written row begins like this one; if not, it is not found.
    pub fn may_find(&self, row: &str) -> bool {
        self.seeds.contains_key(&self.seed(row.as_bytes()))
    }

    /// Bytes and rows that are kept.
    #[cfg(test)]
    pub fn size(&self) -> (usize, usize) {
        (self.text.len(), self.marks.len())
    }

    fn seed(&self, bytes: &[u8]) -> u64 {
        // Another value than a whole row of the same letters has.
        !self.prints.bytes(&bytes[..bytes.len().min(SEED)])
    }

    /// Forgets the older half.
    fn shrink(&mut self) {
        let first = self.marks.len().saturating_sub(KEEP_ROWS);
        let first = self.marks.get(first).map_or(self.dropped, |mark| mark.at);
        let cut = (self.text.len().saturating_sub(KEEP)).max((first - self.dropped) as usize);
        self.text.drain(..cut);
        self.dropped += cut as u64;
        let gone = self.marks.partition_point(|mark| mark.at < self.dropped);
        for mark in self.marks.drain(..gone) {
            if let Some(known) = self.rows.get_mut(&mark.words) {
                known.times = known.times.saturating_sub(u32::from(!mark.copy));
            }
        }
        let gone = gone as u32;
        for mark in &mut self.marks {
            if mark.older != NONE {
                mark.older = mark.older.checked_sub(gone).unwrap_or(NONE);
            }
        }
        let keep = |mark: &mut u32| {
            let kept = mark.checked_sub(gone);
            *mark = kept.unwrap_or(NONE);
            kept.is_some()
        };
        self.rows.retain(|_, known| keep(&mut known.mark));
        self.seeds.retain(|_, mark| keep(mark));
    }

    fn at(&self, position: u64) -> Option<&[u8]> {
        let from = position.checked_sub(self.dropped)?;
        self.text.get(usize::try_from(from).ok()?..)
    }

    fn matches(&self, at: u64, words: Words<'_>) -> bool {
        let Some(from) = at.checked_sub(self.dropped) else {
            return false;
        };
        let (before, _) = self.text.split_at(from as usize);
        before.ends_with(words.before.as_bytes()) && self.goes_on(at, words)
    }

    /// Whether the row and what is behind it stand at a position.
    fn goes_on(&self, at: u64, words: Words<'_>) -> bool {
        let rest = self
            .at(at)
            .and_then(|text| text.strip_prefix(words.row.as_bytes()));
        rest.is_some_and(|rest| {
            rest.starts_with(words.behind.as_bytes())
                && (!words.ends || self.is_row_end(at + words.row.len() as u64, rest))
        })
    }

    fn is_row_end(&self, end: u64, rest: &[u8]) -> bool {
        matches!(rest.first(), None | Some(b'\n'))
            || self
                .marks
                .binary_search_by_key(&end, |mark| mark.at)
                .is_ok()
    }

    /// The row that holds a position.
    fn mark_at(&mut self, position: u64) -> Option<&mut Mark> {
        let behind = self.marks.partition_point(|mark| mark.at <= position);
        self.marks.get_mut(behind.checked_sub(1)?)
    }

    /// A row that only flashed where it was written has now a place that shows it.
    pub fn stands(&mut self, found: Found) {
        if let Some(mark) = found.end.checked_sub(1).and_then(|at| self.mark_at(at)) {
            mark.flashed = false;
        }
    }

    /// Finds a row among its neighbours' words. `after` is where the row above
    /// it was found. One whose place shows it goes before one that flashed.
    pub fn find(&self, words: Words<'_>, after: Option<Found>) -> Option<Found> {
        let row = words.row.as_bytes();
        let end = |at: u64| at + row.len() as u64;
        if let Some(after) = after
            && self.goes_on(after.end, words)
        {
            let behind = self.marks.partition_point(|mark| mark.at <= after.end);
            let mark = behind.checked_sub(1).and_then(|at| self.marks.get(at));
            return Some(Found {
                end: end(after.end),
                link: None,
                flashed: mark.is_some_and(|mark| mark.flashed),
            });
        }
        let found = |mark: &Mark| {
            // A row continued by others ends inside the text of the last.
            let whole = self
                .at(end(mark.at))
                .is_some_and(|rest| matches!(rest.first(), None | Some(b'\n')));
            Found {
                end: end(mark.at),
                link: whole.then_some(mark.link),
                flashed: mark.flashed,
            }
        };
        let mut flashed = None;
        let same = self.rows.get(&self.prints.bytes(row));
        if let Some(mark) = same.and_then(|known| self.marks.get(known.mark as usize))
            && self.matches(mark.at, words)
        {
            if !mark.flashed {
                return Some(found(mark));
            }
            flashed = Some(found(mark));
        }
        let mut next = self.seeds.get(&self.seed(row)).copied().unwrap_or(NONE);
        for _ in 0..TRIES {
            let Some(mark) = self.marks.get(next as usize) else {
                break;
            };
            if self.matches(mark.at, words) {
                if !mark.flashed {
                    return Some(found(mark));
                }
                flashed = flashed.or_else(|| Some(found(mark)));
            }
            next = mark.older;
        }
        flashed
    }
}
