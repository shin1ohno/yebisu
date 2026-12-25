//! What a search finds: a line, its place, and the part that matched.

use super::{
    BAD,
    unit::{Folded, Goes, Spot, Unit},
};
use crate::{
    Result,
    model::{Moment, Origin, Place, TerminalUid},
    normal::{normalize, signs_agree},
};
use memchr::memmem::Finder;
use std::{iter::successors, ops::Range};

/// Bytes of a hit's text: some before the match, and all together. A longer
/// match shows its start.
const BEFORE: usize = 160;
const SHOWN: usize = 640;
/// Matches that end in one line and are asked one by one whether their signs
/// agree.
const TRIES: usize = 64;

/// The order of hits: the greater rank is the better hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    /// The text has the signs `>` and `|` where the query has them.
    pub agrees: bool,
    pub at: Moment,
    pub seq: u64,
    pub uid: TerminalUid,
    /// Counts the lines of the stream in the file, for lines of one moment.
    pub line: u64,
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

    /// The lines of the last unit in which a match ends, each once. `find` looks
    /// for the folded phrase of `len` bytes; `signed` is the query if it has
    /// signs.
    pub fn matches(&self, find: &Finder<'_>, signed: Option<&str>) -> Result<Vec<Match>> {
        let len = find.needle().len();
        let look = |range: Range<usize>| -> Option<usize> {
            let start = range.start;
            find.find(self.text.as_bytes().get(range)?)
                .map(|at| at + start)
        };
        let mut matches = Vec::new();
        for number in self.own..self.lines.len() {
            let own = self.lines.get(number).map_or(0..0, |line| line.2.clone());
            // One that is whole in this line says more than one that runs in.
            let inside = || look(own.clone());
            let running_in = || {
                let from = (own.start + 1).saturating_sub(len);
                look(from..own.end).filter(|at| *at < own.start)
            };
            let Some(first) = inside().or_else(running_in) else {
                continue;
            };
            let agreeing = signed.and_then(|query| {
                let agrees = |at: &usize| signs_agree(&self.around(&(*at..at + len)), query);
                let next = |at: &usize| look(at + 1..own.end);
                if signs_agree(self.original(number), query) {
                    // One of those in this line does; show it if it is near.
                    let mut tries = successors(inside(), next).take(TRIES);
                    return tries.find(agrees).or_else(inside);
                }
                let before = |at: &usize| *at < own.start;
                let tries = successors(running_in(), |at| next(at).filter(before));
                tries.take(TRIES).find(agrees)
            });
            let agrees = signed.is_none() || agreeing.is_some();
            let start = agreeing.unwrap_or(first);
            matches.push(self.matched(number, start..start + len, agrees)?);
        }
        Ok(matches)
    }

    /// The first of the lines that hold a part of `found`.
    fn first_line(&self, found: &Range<usize>) -> usize {
        self.lines
            .partition_point(|(_, _, line)| line.end <= found.start)
    }

    fn matched(&self, last: usize, found: Range<usize>, agrees: bool) -> Result<Match> {
        let first = self.first_line(&found);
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

    /// The original text of a match with all that folding dropped beside it.
    fn around(&self, found: &Range<usize>) -> String {
        let first = self.first_line(found);
        let mut out = String::new();
        for line in first..self.lines.len() {
            if self
                .lines
                .get(line)
                .is_none_or(|(_, _, range)| range.start >= found.end)
            {
                break;
            }
            if line > first && self.goes(line - 1) == Goes::Joins {
                out.push('\n');
            }
            let text = self.original(line);
            let part = self.part(line, found);
            let normal = normalize(text);
            let from = part.start.checked_sub(1).and_then(|at| normal.back.get(at));
            let to = normal.back.get(part.end);
            let from = from.map_or(0, |(_, end)| *end as usize);
            let to = to.map_or(text.len(), |(start, _)| *start as usize);
            out.push_str(text.get(from..to).unwrap_or_default());
        }
        out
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
