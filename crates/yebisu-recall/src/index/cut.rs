//! Cuts one stream into units. Where depends on its lines alone, so a file that
//! was merged is the file that would have been written at once.

use super::{
    marked::{LEAD, tail},
    unit::{Goes, Spot, mark_line, write},
};
use crate::{extract::Line, model::Moment, normal::fold};

/// Bytes of a line that stay together.
const PIECE: usize = 8 << 10;
/// Bytes of folded text of a full unit, and of text with much that folding
/// drops.
const FOLDED: usize = 8 << 10;
const TEXT: usize = 32 << 10;
const LINES: usize = 2048;
/// A unit ends when it spans more than an hour, unless it holds next to nothing,
/// and in any case when it spans more than a day. Hits come by their lines' own
/// moments, and a unit that spans a week is read for every recent one.
const HOUR: u64 = 3_600_000;
const LITTLE: usize = 1 << 10;
const DAY: u64 = 24 * HOUR;

/// A unit, ready to be compressed.
pub(super) struct Cut {
    pub content: Vec<u8>,
    pub lines: u32,
    pub first: Moment,
    pub last: Moment,
}

/// The unit of a stream that is still growing.
#[derive(Default)]
pub(super) struct Cutter {
    /// The marked end of the text before, if it runs on.
    lead: String,
    /// The lines as they are indexed.
    marked: String,
    text: String,
    lines: Vec<(usize, Goes, Spot)>,
    first: Moment,
    last: Moment,
}

impl Cutter {
    /// Bytes held.
    pub fn bytes(&self) -> usize {
        self.text.len()
    }

    /// Adds a line; `take` gets each unit that is full.
    pub fn push(&mut self, line: &Line, mut take: impl FnMut(Cut)) {
        let spot = Spot {
            at: line.place.at,
            seq: line.place.seq,
            until: line.until,
        };
        let mut rest = line.text.as_str();
        loop {
            let (piece, after) = rest.split_at(cut_at(rest));
            let goes = match (after.is_empty(), line.joins_next) {
                (false, _) => Goes::On,
                (true, true) => Goes::Joins,
                (true, false) => Goes::Ends,
            };
            self.add(piece, goes, spot, &mut take);
            if after.is_empty() {
                return;
            }
            rest = after;
        }
    }

    fn add(&mut self, text: &str, goes: Goes, spot: Spot, take: &mut impl FnMut(Cut)) {
        if !self.lines.is_empty() {
            let age = self.last.max(spot.at).since(self.first.min(spot.at));
            if age > DAY || age > HOUR && self.marked.len() >= LITTLE {
                take(self.seal());
            }
        }
        if self.lines.is_empty() {
            self.first = spot.at;
            // A match that runs in has the latest moment of all its lines. The
            // unit must not say that it ends before that.
            let runs_in = !self.lead.is_empty();
            self.last = if runs_in {
                self.last.max(spot.at)
            } else {
                spot.at
            };
        }
        self.first = self.first.min(spot.at);
        self.last = self.last.max(spot.at);
        self.text.push_str(text);
        mark_line(text, goes, &mut self.marked);
        self.lines.push((text.len(), goes, spot));
        if self.marked.len() >= FOLDED || self.text.len() >= TEXT || self.lines.len() >= LINES {
            take(self.seal());
        }
    }

    /// The unit as far as it is; `None` when nothing was added since the last.
    pub fn finish(&mut self) -> Option<Cut> {
        (!self.lines.is_empty()).then(|| self.seal())
    }

    fn seal(&mut self) -> Cut {
        let cut = Cut {
            content: write(&self.lead, &self.lines, &self.text, self.first),
            lines: self.lines.len() as u32,
            first: self.first,
            last: self.last,
        };
        let ends = self.lines.last().is_none_or(|line| line.1 == Goes::Ends);
        // A short unit passes on what it was given.
        self.lead.push_str(&self.marked);
        self.lead = if ends {
            String::new()
        } else {
            tail(&self.lead, LEAD).to_owned()
        };
        self.marked.clear();
        self.text.clear();
        self.lines.clear();
        cut
    }
}

/// Where to cut a long line: before a character that stands for itself, so that
/// no mark is parted from its letter, and no sign from the character before it.
fn cut_at(text: &str) -> usize {
    if text.len() <= PIECE {
        return text.len();
    }
    let stands = |c: char| {
        let mut folded = String::new();
        fold(c.encode_utf8(&mut [0; 4]), &mut folded);
        !folded.is_empty()
    };
    let near = text.char_indices().take_while(|(at, _)| *at <= PIECE);
    let end = near.last().map_or(text.len(), |(at, _)| at);
    let mut starts = text[..end].char_indices().rev();
    let good = starts.find(|(_, c)| stands(*c)).map(|(at, _)| at);
    // Text without any such character is not worth more thought.
    good.filter(|at| *at > 0).unwrap_or(end)
}

#[cfg(test)]
#[path = "cut_tests.rs"]
mod tests;
