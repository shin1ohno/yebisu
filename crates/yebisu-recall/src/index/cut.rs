//! Cuts one stream into units. Where depends on its lines alone, so a file that
//! was merged is the file that would have been written at once.

use super::{
    marked::{END, LEAD, mark, tail},
    unit::{FOLDED, Goes, HOUR, LINES, PIECE, Spot, TEXT, write},
};
use crate::{extract::Line, model::Moment, normal::fold};

/// What an hour must hold to be a unit.
const LITTLE: usize = 1 << 10;
const DAY: u64 = 24 * HOUR;
/// No text folds to so many times its bytes.
const GROWS: usize = 16;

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
    /// And the one that is being added.
    piece: String,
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
        let mut most = PIECE;
        loop {
            let (piece, after) = loop {
                let parts = rest.split_at(cut_at(rest, most));
                self.piece.clear();
                mark(parts.0, &mut self.piece);
                // Some characters fold to many, but none to so many (tested).
                if self.piece.len() <= PIECE || most < PIECE / GROWS {
                    break parts;
                }
                most /= 2;
            };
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
        self.marked.push_str(&self.piece);
        if goes == Goes::Ends {
            self.marked.push(END);
        }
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
            tail(&self.lead, LEAD)
        };
        self.marked.clear();
        self.text.clear();
        self.lines.clear();
        cut
    }
}

/// Where to cut a line above `most` bytes: before a character that stands for
/// itself, so that no mark is parted from its letter, and no sign from the
/// character before it.
fn cut_at(text: &str, most: usize) -> usize {
    if text.len() <= most {
        return text.len();
    }
    let stands = |c: char| {
        let mut folded = String::new();
        fold(c.encode_utf8(&mut [0; 4]), &mut folded);
        !folded.is_empty()
    };
    let near = text.char_indices().take_while(|(at, _)| *at <= most);
    let end = near.last().map_or(text.len(), |(at, _)| at);
    let mut starts = text[..end].char_indices().rev();
    let good = starts.find(|(_, c)| stands(*c)).map(|(at, _)| at);
    // Text without any such character is not worth more thought.
    good.filter(|at| *at > 0).unwrap_or(end)
}

#[cfg(test)]
#[path = "cut_tests.rs"]
mod tests;
