//! A unit's content: lines of one stream as they were shown, with their places.
//!
//! ```text
//! lead     the marked end of the text before, when that runs on into this unit
//! count    of lines
//! columns  bytes << 2 | what follows;  moment, number: as steps from the line
//!          before;  until: as a step from the moment
//! text     of all lines, one after the other
//! ```
//!
//! Numbers are LEB128. A line above [`PIECE`] is several lines here, each with
//! [`Goes::On`] but the last.

use super::{BAD, marked};
use crate::{Result, codec::Reader, model::Moment, normal::fold};
use std::ops::Range;

const WHAT: &str = "index file";
/// Bytes a unit's content can have.
pub(super) const MOST: usize = 128 << 10;
/// Bytes of a line that stay together, as it was shown and as it folds: no line
/// that a terminal or a session record gives is longer.
pub(super) const PIECE: usize = 16 << 10;
/// Bytes of folded text of a full unit, and of text with much that folding
/// drops. A unit has less before its last line. A reader holds everybody to
/// that: a few bytes can unpack to 128 KiB and fold to ten times as much.
pub(super) const FOLDED: usize = 8 << 10;
pub(super) const TEXT: usize = 32 << 10;
pub(super) const LINES: usize = 2048;
/// A unit also ends when it spans more than an hour, unless it holds next to
/// nothing, and in any case when it spans more than a day. Hits come by their
/// lines' own moments, and a unit that spans a week is read for every recent one.
/// Who reads a file relies on all of these: see [`super::IndexFile`].
pub(super) const HOUR: u64 = 3_600_000;
/// The least a line takes: a number in each column.
pub(super) const LEAST: usize = 4;

/// What follows a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Goes {
    /// Nothing that a match may run on into.
    Ends = 0,
    /// The line that stood below it.
    Joins = 1,
    /// More of the same line.
    On = 2,
}

/// Where a line stood, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spot {
    pub at: Moment,
    pub seq: u64,
    pub until: Moment,
}

/// A unit's content, unpacked.
#[derive(Debug)]
pub(super) struct Unit {
    lead: String,
    text: String,
    /// For each line, where its text ends and what follows.
    lines: Vec<(u32, Goes)>,
    /// The other columns.
    columns: Vec<u8>,
    /// The unit's first moment, from which the steps go.
    first: Moment,
}

/// A unit's text as search compares it.
#[derive(Debug, Default)]
pub(super) struct Folded {
    /// The lead, then the lines, with [`marked::END`] behind each that ends.
    pub text: String,
    /// Where the first line starts.
    pub own: usize,
    /// Where each line starts and ends.
    pub lines: Vec<Range<usize>>,
}

impl Unit {
    /// `lines` and `first` are what the directory says of it.
    pub fn read(mut content: Vec<u8>, lines: usize, first: Moment) -> Result<Self> {
        let whole = content.len();
        let mut from = Reader::new(&content);
        let lead = from.text(whole, WHAT)?.to_owned();
        if from.count(whole / LEAST, WHAT)? != lines {
            return Err(BAD);
        }
        let mut read = Vec::with_capacity(lines);
        let mut end = 0;
        for _ in 0..lines {
            let number = from.number(WHAT)?;
            let goes = match number & 3 {
                0 => Goes::Ends,
                1 => Goes::Joins,
                2 => Goes::On,
                _ => return Err(BAD),
            };
            end += number >> 2;
            if end > whole as u64 {
                return Err(BAD);
            }
            read.push((end as u32, goes));
        }
        let columns = whole - from.remaining();
        let text = (whole - end as usize).checked_sub(columns).ok_or(BAD)?;
        let text = String::from_utf8(content.split_off(columns + text)).map_err(|_| BAD)?;
        content.drain(..columns);
        let mut start = 0;
        for (end, _) in &read {
            let end = *end as usize;
            if !text.is_char_boundary(end) || end - start > PIECE {
                return Err(BAD);
            }
            start = end;
        }
        if text.len() > TEXT + PIECE {
            return Err(BAD);
        }
        Ok(Self {
            lead,
            text,
            lines: read,
            columns: content,
            first,
        })
    }

    /// How many lines, counting the parts of a long one.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&self, line: usize) -> &str {
        let end = |line: usize| self.lines.get(line).map_or(0, |(end, _)| *end as usize);
        let start = line.checked_sub(1).map_or(0, end);
        self.text.get(start..end(line)).unwrap_or_default()
    }

    pub fn goes(&self, line: usize) -> Goes {
        self.lines.get(line).map_or(Goes::Ends, |(_, goes)| *goes)
    }

    /// Whether the text before this unit runs on into it.
    pub fn has_lead(&self) -> bool {
        !self.lead.is_empty()
    }

    /// Every line's place. Apart from the text, for most units that are searched
    /// turn out not to hold the phrase.
    pub fn spots(&self) -> Result<Vec<Spot>> {
        let mut from = Reader::new(&self.columns);
        let mut column = |start: u64| -> Result<Vec<u64>> {
            let mut value = start;
            let mut step = || {
                value = value.wrapping_add_signed(from.signed(WHAT)?);
                Ok(value)
            };
            self.lines.iter().map(|_| step()).collect()
        };
        let (at, seq) = (column(self.first.0)?, column(0)?);
        let mut spots = Vec::with_capacity(at.len());
        for (at, seq) in at.into_iter().zip(seq) {
            let until = at.wrapping_add_signed(from.signed(WHAT)?);
            spots.push(Spot {
                at: Moment(at),
                seq,
                until: Moment(until),
            });
        }
        if from.is_empty() { Ok(spots) } else { Err(BAD) }
    }

    /// Folds the lead and the lines into `out`.
    pub fn fold(&self, out: &mut Folded) -> Result<()> {
        out.text.clear();
        out.lines.clear();
        marked::unmark(&self.lead, &mut out.text);
        out.own = out.text.len();
        for line in 0..self.len() {
            let start = out.text.len();
            fold(self.line(line), &mut out.text);
            out.lines.push(start..out.text.len());
            if self.goes(line) == Goes::Ends {
                out.text.push(marked::END);
            }
            if out.text.len() - out.own > FOLDED + PIECE {
                return Err(BAD);
            }
        }
        Ok(())
    }

    /// The lead and the lines as they are indexed.
    #[cfg(feature = "write")]
    pub fn mark(&self, out: &mut String) {
        out.clear();
        out.push_str(&self.lead);
        for line in 0..self.len() {
            marked::mark(self.line(line), out);
            if self.goes(line) == Goes::Ends {
                out.push(marked::END);
            }
        }
    }
}

/// The content of a unit with these lines, whose text is `text`.
#[cfg(feature = "write")]
pub(super) fn write(
    lead: &str,
    lines: &[(usize, Goes, Spot)],
    text: &str,
    first: Moment,
) -> Vec<u8> {
    use crate::codec::Writer;
    let mut out = Vec::with_capacity(text.len() + lines.len() * 8 + lead.len() + 16);
    out.text(lead);
    out.number(lines.len() as u64);
    for (bytes, goes, _) in lines {
        out.number((*bytes as u64) << 2 | *goes as u64);
    }
    let step = |to: u64, from: u64| to.wrapping_sub(from).cast_signed();
    let mut before = first.0;
    for (_, _, spot) in lines {
        out.signed(step(spot.at.0, before));
        before = spot.at.0;
    }
    before = 0;
    for (_, _, spot) in lines {
        out.signed(step(spot.seq, before));
        before = spot.seq;
    }
    for (_, _, spot) in lines {
        out.signed(step(spot.until.0, spot.at.0));
    }
    out.extend_from_slice(text.as_bytes());
    out
}

#[cfg(all(test, feature = "write"))]
#[path = "unit_tests.rs"]
mod tests;
