//! What a search finds: a line, its place, and the part that matched.

use super::{
    BAD,
    marked::{END, is_mark, keep_signs},
    query::Words,
    unit::{Folded, Goes, Spot, Unit},
};
use crate::{
    Result,
    model::{Moment, Origin, Place, TerminalUid},
    normal::normalize,
};
use std::ops::Range;

/// Bytes of a hit's text: some before the match, and all together. A longer
/// match shows its start.
const BEFORE: usize = 160;
const SHOWN: usize = 640;

/// The order of hits: the greater rank is the better hit. No two hits of files
/// with different names have the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    /// The text has the signs `>` and `|` where the query has them. One beside
    /// the phrase must stand in the same line: a row above that ends with it does
    /// not count.
    pub agrees: bool,
    pub at: Moment,
    pub uid: TerminalUid,
    /// The file's name ([`super::Extent::id`]) and the line's number in it, counted
    /// within the stream: for lines of one moment, as many of a session record
    /// are.
    pub file: u64,
    pub line: u64,
    pub seq: u64,
}

/// A line that holds the phrase; the lines, when it runs on across several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub rank: Rank,
    pub origin: Origin,
    /// The last moment at which all of it is known to have been on the screen.
    pub until: Moment,
    /// The original text around the match, with a line break between lines.
    pub text: String,
    /// The bytes of `text` that matched.
    pub found: Range<usize>,
    /// Whether the line has more text before and behind `text`.
    pub cut: (bool, bool),
}

impl Hit {
    /// The latest of the places of the lines that matched.
    pub fn place(&self) -> Place {
        Place {
            uid: self.rank.uid,
            at: self.rank.at,
            seq: self.rank.seq,
        }
    }
}

/// A phrase with its signs, and how to find it in one pass however often it
/// begins: rows of dots with a sign here and there are nothing special.
#[derive(Debug)]
pub(super) struct Signed {
    text: String,
    /// For each byte, how many bytes at the start of the phrase also end there.
    falls: Vec<usize>,
    /// Signs before its first letter and behind the last.
    beside: (usize, usize),
}

impl Signed {
    pub fn new(text: String) -> Self {
        let bytes = text.as_bytes();
        let mut falls = vec![0; bytes.len()];
        let mut held = 0;
        for (at, byte) in bytes.iter().enumerate().skip(1) {
            while held > 0 && bytes[held] != *byte {
                held = falls[held - 1];
            }
            held += usize::from(bytes[held] == *byte);
            falls[at] = held;
        }
        let before = text.len() - text.trim_start_matches(is_mark).len();
        let behind = text.len() - text.trim_end_matches(is_mark).len();
        Self {
            falls,
            beside: (before, behind),
            text,
        }
    }

    /// Calls `take` with the start of each match, also of those that overlap.
    fn each(&self, text: &str, mut take: impl FnMut(usize)) {
        let bytes = self.text.as_bytes();
        let mut held = 0;
        for (at, byte) in text.bytes().enumerate() {
            while held > 0 && bytes.get(held) != Some(&byte) {
                held = self.falls[held - 1];
            }
            held += usize::from(bytes.get(held) == Some(&byte));
            if held == bytes.len() {
                take(at + 1 - held);
            }
        }
    }
}

/// Lines a match may touch: a unit, and those before it when it runs on from
/// them.
pub(super) struct Passage {
    /// The oldest first; the last one is the unit in question.
    units: Vec<Unit>,
    spots: Vec<Vec<Spot>>,
    text: String,
    /// Each line's unit, number in it, and stretch of `text`.
    lines: Vec<(usize, usize, Range<usize>)>,
    /// The first line of the last unit.
    own: usize,
}

/// A match in a [`Passage`].
pub(super) struct Match {
    pub at: Moment,
    pub seq: u64,
    pub until: Moment,
    pub agrees: bool,
    /// The line it ends in, counted in its unit.
    pub line: usize,
    lines: Range<usize>,
    found: Range<usize>,
}

impl Passage {
    /// `units` from the oldest, each with its folded text; each runs on into the
    /// next one.
    pub fn new(units: Vec<(Unit, Folded)>) -> Result<Self> {
        let mut passage = Self {
            units: Vec::with_capacity(units.len()),
            spots: Vec::with_capacity(units.len()),
            text: String::new(),
            lines: Vec::new(),
            own: 0,
        };
        for (number, (unit, folded)) in units.into_iter().enumerate() {
            passage.own = passage.lines.len();
            let shift = |at: usize| at - folded.own + passage.text.len();
            for (line, range) in folded.lines.iter().enumerate() {
                let range = shift(range.start)..shift(range.end);
                passage.lines.push((number, line, range));
            }
            passage
                .text
                .push_str(folded.text.get(folded.own..).ok_or(BAD)?);
            passage.spots.push(unit.spots()?);
            passage.units.push(unit);
        }
        Ok(passage)
    }

    fn original(&self, line: usize) -> &str {
        self.lines
            .get(line)
            .and_then(|(unit, line, _)| Some(self.units.get(*unit)?.line(*line)))
            .unwrap_or_default()
    }

    fn goes(&self, line: usize) -> Goes {
        self.lines
            .get(line)
            .and_then(|(unit, line, _)| Some(self.units.get(*unit)?.goes(*line)))
            .unwrap_or(Goes::Ends)
    }

    /// The lines of the last unit in which a match ends, each once.
    pub fn matches(&self, words: &Words) -> Result<Vec<Match>> {
        let len = words.text.len();
        let look = |range: Range<usize>| -> Option<usize> {
            let start = range.start;
            let text = self.text.as_bytes().get(range)?;
            words.whole.find(text).map(|at| at + start)
        };
        let own = self.lines.get(self.own..).unwrap_or_default();
        let found = own.iter().map(|(_, _, own)| {
            // One that is whole in this line says more than one that runs in.
            look(own.clone()).or_else(|| {
                let from = (own.start + 1).saturating_sub(len);
                look(from..own.end).filter(|at| *at < own.start)
            })
        });
        let found: Vec<Option<usize>> = found.collect();
        let signed = words.signed.as_ref();
        let agreeing = signed.map(|signed| self.agreeing(signed, &found, len));
        let mut matches = Vec::new();
        for (line, any) in found.iter().enumerate() {
            let of_line = |found: &Vec<_>| found.get(line).copied().flatten();
            let agreeing: Option<usize> = agreeing.as_ref().and_then(of_line);
            let agrees = signed.is_none() || agreeing.is_some();
            if let Some(start) = agreeing.or(*any) {
                matches.push(self.matched(self.own + line, start..start + len, agrees)?);
            }
        }
        Ok(matches)
    }

    /// For each line of the last unit, where in `text` a match starts that ends
    /// in it and has the signs too. One that is whole in the line goes first.
    /// `any` is the same for a match of `len` bytes with any signs or none.
    fn agreeing(&self, signed: &Signed, any: &[Option<usize>], len: usize) -> Vec<Option<usize>> {
        // Folding again costs more than the search, so only lines that a match can
        // touch are. The others stay empty: all of them are further away from the
        // line in which it ends than it is long.
        let mut touched = vec![false; self.lines.len()];
        let mut before = 0;
        for (number, (_, _, line)) in self.lines.iter().enumerate().skip(self.own) {
            if any.get(number - self.own).is_some_and(Option::is_some) {
                let from = self.first_line((line.start + 1).saturating_sub(len));
                if let Some(lines) = touched.get_mut(from.max(before)..=number) {
                    lines.fill(true);
                }
                before = number + 1;
            }
        }
        let mut text = String::new();
        let mut lines = Vec::with_capacity(self.lines.len());
        for (number, (_, _, folded)) in self.lines.iter().enumerate() {
            let start = text.len();
            if touched.get(number) == Some(&true) {
                let folded = self.text.get(folded.clone()).unwrap_or_default();
                keep_signs(self.original(number), folded, &mut text);
            }
            lines.push(start..text.len());
            if self.goes(number) == Goes::Ends {
                text.push(END);
            }
        }
        let signs: Vec<usize> = text.match_indices(is_mark).map(|(at, _)| at).collect();
        let mut found = vec![None; self.lines.len() - self.own];
        // The lines of the first letter and of the last one. Matches come in
        // their order, so these only rise.
        let (mut first, mut last) = (0, 0);
        let line = |number: usize| lines.get(number).cloned().unwrap_or(0..usize::MAX);
        signed.each(&text, |at| {
            let end = at + signed.text.len();
            let letters = at + signed.beside.0..end - signed.beside.1;
            while line(first).end <= letters.start {
                first += 1;
            }
            while line(last).end < letters.end {
                last += 1;
            }
            if at < line(first).start || end > line(last).end {
                return;
            }
            let own = last.checked_sub(self.own).and_then(|at| found.get_mut(at));
            if let Some(own) = own {
                let is_better = |(before, _): &(usize, usize)| *before < last && first == last;
                if own.as_ref().is_none_or(is_better) {
                    *own = Some((first, letters.start));
                }
            }
        });
        // Without its signs, the line is what it is in the passage.
        let letters = |at: usize| at - signs.partition_point(|sign| *sign < at);
        let start = |(number, at): (usize, usize)| {
            let folded = self.lines.get(number).map_or(0, |(_, _, line)| line.start);
            folded + letters(at) - letters(line(number).start)
        };
        found.into_iter().map(|found| found.map(start)).collect()
    }

    /// The line that has the byte at `at` of the text.
    fn first_line(&self, at: usize) -> usize {
        self.lines.partition_point(|(_, _, line)| line.end <= at)
    }

    fn matched(&self, last: usize, found: Range<usize>, agrees: bool) -> Result<Match> {
        let first = self.first_line(found.start);
        let mut latest = (Moment(0), 0);
        let mut until = Moment(u64::MAX);
        for (unit, line, range) in self.lines.get(first..=last).ok_or(BAD)? {
            if range.is_empty() {
                continue;
            }
            let spots = self.spots.get(*unit).ok_or(BAD)?;
            let spot = spots.get(*line).ok_or(BAD)?;
            latest = latest.max((spot.at, spot.seq));
            until = until.min(spot.until);
        }
        Ok(Match {
            at: latest.0,
            seq: latest.1,
            until: until.max(latest.0),
            agrees,
            line: last - self.own,
            lines: first..last + 1,
            found,
        })
    }

    /// The part of a line that `found` covers, in the line's folded text.
    fn part(&self, line: usize, found: &Range<usize>) -> Range<usize> {
        let range = self
            .lines
            .get(line)
            .map_or(0..0, |(_, _, range)| range.clone());
        let inside = |at: usize| at.clamp(range.start, range.end) - range.start;
        inside(found.start)..inside(found.end)
    }

    /// The text to show for a match, the matched bytes in it, and whether there
    /// is more on either side.
    pub fn show(&self, matched: &Match) -> (String, Range<usize>, (bool, bool)) {
        let mut out = String::new();
        let mut found = 0..0;
        let mut cut = (false, false);
        let last = matched.lines.end.saturating_sub(1);
        for line in matched.lines.clone() {
            let text = self.original(line);
            let mut show = 0..text.len();
            if line == matched.lines.start || line == last {
                let part = self.part(line, &matched.found);
                let source = normalize(text).source(part).unwrap_or(0..text.len());
                if line == matched.lines.start {
                    show.start = start_of(text, source.start.saturating_sub(BEFORE));
                    let runs_on = line.checked_sub(1).map(|line| self.goes(line));
                    cut.0 = show.start > 0 || runs_on == Some(Goes::On);
                    found.start = source.start - show.start;
                }
                if line == last {
                    found.end = out.len() + source.end.saturating_sub(show.start);
                }
            }
            let room = SHOWN.saturating_sub(out.len());
            if show.len() > room {
                show.end = start_of(text, show.start + room);
                cut.1 = true;
            }
            out.push_str(text.get(show).unwrap_or_default());
            if cut.1 {
                break;
            }
            cut.1 = line == last && self.goes(line) == Goes::On;
            if line < last && self.goes(line) == Goes::Joins {
                out.push('\n');
            }
        }
        if cut.1 && (found.end == 0 || found.end > out.len()) {
            found.end = out.len();
        }
        found.start = found.start.min(out.len());
        (out, found, cut)
    }
}

/// The last start of a character at or before `at`.
fn start_of(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(all(test, feature = "write"))]
#[path = "hit_tests.rs"]
mod tests;
