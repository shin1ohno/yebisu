//! The rows of one look, in order, and the words around a row.

use super::{
    chain::{Item, Link},
    past::{Found, Words},
    row::{self, Flow, Row},
    stand::Stand,
};
use crate::model::{Moment, Place, TerminalUid};
use std::{ops::Range, sync::Arc};

/// Characters of the neighbours that a remembered phrase may reach into.
const REACH: usize = 40;
/// Places of the same words that are looked at.
const TRIES: usize = 64;
/// A spot that was reworded so often shows a clock or a counter.
pub(super) const RESTLESS: u8 = 2;

/// A row on the screen and what was done about it.
#[derive(Clone)]
pub(super) struct Shown {
    pub row: Arc<Row>,
    /// The first look that saw it.
    pub born: Place,
    /// Until when it was on the screen, if it waits above it now.
    pub until: Option<Moment>,
    /// Since when its letters stand together.
    pub stand: Stand,
    pub written: bool,
    /// Where it was written, if that is known.
    pub link: Option<Link>,
    /// Where it was found among the written text.
    pub found: Option<Found>,
    /// To be written even if it repeats something.
    pub news: bool,
    /// Counted among the rows that were drawn since the last clear.
    pub counted: bool,
    /// It is part of a whole row that is read as well, and no text runs from
    /// or into it: not to be written on its own.
    pub spare: bool,
    /// It stands on the normal screen, where columns are not read by themselves.
    pub table: bool,
    /// How often this spot was reworded, other than by growing.
    pub changes: u8,
    /// It took the place of other words.
    pub fluid: bool,
    /// Its words got more just now, and there may be more to come.
    pub growing: bool,
    /// An earlier, shorter form was written there.
    pub grew: Option<Link>,
    /// Where the row was written that stood above this one before it left.
    pub follows: Option<Link>,
    /// It came and went between two looks, and its place does not show it.
    pub flashed: bool,
}

impl Default for Shown {
    fn default() -> Self {
        let nowhere = Place {
            uid: TerminalUid([0; 16]),
            at: Moment(0),
            seq: 0,
        };
        Self::new(Arc::default(), nowhere, Moment(0))
    }
}

impl Shown {
    /// A row that was first seen at `born` and not there until `since`.
    pub fn new(row: Arc<Row>, born: Place, since: Moment) -> Self {
        Self {
            stand: Stand::new(&row.folded, since),
            row,
            born,
            until: None,
            written: false,
            link: None,
            found: None,
            news: false,
            counted: false,
            spare: false,
            table: false,
            changes: 0,
            fluid: false,
            growing: false,
            grew: None,
            follows: None,
            flashed: false,
        }
    }

    /// Nothing is left to write.
    pub fn is_done(&self) -> bool {
        self.written || self.spare || self.row.is_blank()
    }

    pub fn item(&self, until: Moment) -> Item {
        Item {
            row: self.row.clone(),
            place: self.born,
            until: self.until.unwrap_or(until).max(self.born.at),
            news: self.news,
            table: self.table,
        }
    }
}

/// Whether a phrase may run from a row into the one below. When their shape
/// leaves that open, it matters how they came to be: text that a program wraps
/// is drawn from top to bottom, so a row that was there before the one above it
/// got its words, or that keeps being reworded, is a neighbour by chance.
pub(super) fn goes_on(rows: &[Shown], at: usize) -> bool {
    let (Some(above), Some(below)) = (rows.get(at), rows.get(at + 1)) else {
        return false;
    };
    let restless = below.changes >= RESTLESS;
    let older = below.born < above.born;
    match row::flow(|at| rows.get(at).map(|shown| &*shown.row), at) {
        Flow::Ends => false,
        Flow::May => !restless && !(above.fluid && older),
        Flow::Full => !(above.growing && (restless || older)),
        Flow::Wraps => true,
    }
}

/// Which row of a look is which of the next one.
pub(super) struct Pairs {
    pub new_of: Vec<Option<usize>>,
    pub old_of: Vec<Option<usize>>,
}

impl Pairs {
    /// Pairs equal rows, `print` being the fingerprints of the `count` new
    /// ones: first at the same number, which scrolling does not change because
    /// passed rows are counted; then wherever they moved.
    pub fn new(old: &[Shown], count: usize, print: impl Fn(usize) -> u64) -> Self {
        let mut pairs = Self {
            new_of: vec![None; old.len()],
            old_of: vec![None; count],
        };
        for (at, old) in old.iter().enumerate().take(count) {
            if old.row.print == print(at) {
                pairs.new_of[at] = Some(at);
                pairs.old_of[at] = Some(at);
            }
        }
        let mut moved: Vec<(u64, usize)> = old
            .iter()
            .enumerate()
            .filter(|(at, old)| pairs.new_of[*at].is_none() && !old.row.is_blank())
            .map(|(at, old)| (old.row.print, at))
            .collect();
        if moved.is_empty() {
            return pairs;
        }
        moved.sort_unstable();
        for at in 0..count {
            if pairs.old_of[at].is_some() {
                continue;
            }
            let print = print(at);
            let first = moved.partition_point(|(other, _)| *other < print);
            let from = moved[first..]
                .iter()
                .take_while(|(other, _)| *other == print)
                .find(|(_, from)| pairs.new_of[*from].is_none());
            if let Some((_, from)) = from {
                pairs.new_of[*from] = Some(at);
                pairs.old_of[at] = Some(*from);
            }
        }
        pairs
    }

    /// The new row that took the place of a gone one, judged by its neighbours.
    pub fn heir(&self, at: usize) -> Option<usize> {
        let new_of = |old: usize| self.new_of.get(old).copied().flatten();
        let above = (0..at)
            .rev()
            .find_map(|above| new_of(above).map(|new| new + (at - above)));
        let below = (at + 1..self.new_of.len())
            .find_map(|below| new_of(below).map(|new| new.checked_sub(below - at)));
        let is_new = |heir: &usize| self.old_of.get(*heir).is_some_and(Option::is_none);
        above
            .filter(is_new)
            .or(below.flatten().filter(is_new))
            .or(Some(at).filter(is_new))
    }
}

/// A row with the words before and behind it that belong to the same text.
pub(super) struct Around {
    before: String,
    row: Arc<Row>,
    behind: String,
    ends: bool,
}

impl Around {
    /// A row answers for the phrases that run into it from above. For those
    /// that run from it into the row below it answers only with `behind`: when
    /// the row below will not do so itself.
    pub fn new(rows: &[Shown], at: usize, behind: bool) -> Self {
        let mut before = String::new();
        let mut first = at;
        while first > 0 && before.chars().count() < REACH && goes_on(rows, first - 1) {
            first -= 1;
            before.insert_str(0, &rows[first].row.folded);
        }
        let extra = before.chars().count().saturating_sub(REACH);
        if let Some((cut, _)) = before.char_indices().nth(extra) {
            before.drain(..cut);
        }
        let below = behind;
        let mut behind = String::new();
        let mut last = at;
        while below && behind.chars().count() < REACH && goes_on(rows, last) {
            last += 1;
            behind.push_str(&rows[last].row.folded);
        }
        if let Some((cut, _)) = behind.char_indices().nth(REACH) {
            behind.truncate(cut);
        }
        Self {
            before,
            row: rows[at].row.clone(),
            behind,
            ends: !goes_on(rows, at),
        }
    }

    pub fn words(&self) -> Words<'_> {
        Words {
            before: &self.before,
            row: &self.row.folded,
            behind: &self.behind,
            ends: self.ends,
        }
    }
}

/// The text of a look, with rows joined where a phrase may run across.
pub(super) struct Joined {
    text: String,
    /// Where each row begins.
    starts: Vec<usize>,
}

impl Joined {
    pub fn new(rows: &[Shown]) -> Self {
        let mut text = String::new();
        let mut starts = Vec::with_capacity(rows.len());
        for (at, shown) in rows.iter().enumerate() {
            starts.push(text.len());
            text.push_str(&shown.row.folded);
            if !goes_on(rows, at) {
                text.push('\n');
            }
        }
        Self { text, starts }
    }

    /// Where the words stand. `heir` is the row that took the place of this
    /// one: if its text begins with the same words, they grew.
    fn positions(&self, words: Words<'_>, heir: Option<usize>) -> impl Iterator<Item = usize> {
        let needle = [words.before, words.row, words.behind].concat();
        let (before, len, ends) = (words.before.len(), words.row.len(), words.ends);
        // The finder owns its needle, so the words need not live as long.
        let finder = memchr::memmem::Finder::new(needle.as_bytes()).into_owned();
        let mut from = 0;
        std::iter::from_fn(move || {
            let found = finder.find(self.text.as_bytes().get(from..)?)?;
            from += found + 1;
            Some(from - 1 + before)
        })
        .take(TRIES)
        .filter(move |at| {
            let end = at + len;
            !ends
                || self.text.as_bytes().get(end) == Some(&b'\n')
                || self.starts.binary_search(&end).is_ok()
                || heir.is_some_and(|row| self.starts.get(row) == Some(at))
        })
    }

    /// The rows that hold `len` bytes of the text.
    fn rows(&self, at: usize, len: usize) -> Range<usize> {
        let first = self
            .starts
            .partition_point(|start| *start <= at)
            .saturating_sub(1);
        let last = self.starts.partition_point(|start| *start < at + len);
        first..last.max(first + 1)
    }

    /// The rows that now show the same words among the same neighbours.
    pub fn find(&self, around: &Around, heir: Option<usize>) -> Option<Range<usize>> {
        let at = self.positions(around.words(), heir).next()?;
        Some(self.rows(at, around.row.folded.len()))
    }

    /// All places of the words, as rows.
    pub fn places(&self, around: &Around) -> impl Iterator<Item = Range<usize>> {
        let len = around.row.folded.len();
        self.positions(around.words(), None)
            .map(move |at| self.rows(at, len))
    }

    /// Whether every phrase that touches the row is found here or, by `past`,
    /// among the written text.
    pub fn covers(&self, around: &Around, past: impl Fn(Words<'_>) -> bool) -> bool {
        let has = |words: Words<'_>| self.positions(words, None).next().is_some() || past(words);
        let words = around.words();
        has(words)
            || (words.row.chars().count() >= REACH
                && has(Words {
                    before: "",
                    ..words
                })
                && has(Words {
                    behind: "",
                    ends: false,
                    ..words
                }))
    }
}
