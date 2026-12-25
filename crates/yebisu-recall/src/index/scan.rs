//! Reading units of one file for the best hits.

use super::{
    BAD, Hit, IndexFile, Rank, Source,
    directory::Entry,
    hit::{Match, Passage},
    marked::END,
    query::Words,
    unit::{Folded, Unit},
};
use crate::{
    Result,
    model::{Moment, TerminalUid},
};
use std::{cmp::Reverse, collections::BinaryHeap};

/// Units that a phrase is followed back through. Each holds 8 KiB of text or an
/// hour, so a phrase that runs on further is not one a person looks for.
pub(super) const BACK: usize = 64;
/// Bytes, unpacked and folded, after which a task gives the rest of its units
/// back. Ordinary ones never have so many; those that somebody made to be slow
/// are to take tens of milliseconds at most.
const ENOUGH: usize = 640 << 10;

/// Which hits are of any use.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wanted {
    /// How many at most.
    pub hits: usize,
    /// The last of enough hits that are known already.
    pub above: Option<Rank>,
    /// The last hit of the page before.
    pub below: Option<Rank>,
    /// Those whose signs agree, or the others.
    pub agreeing: bool,
    /// The name of the file, for the hits' ranks.
    pub file: u64,
}

/// What some units gave.
#[derive(Debug, Default)]
pub(super) struct Gained {
    pub hits: Vec<Hit>,
    /// Units that are done with, and how many of them needed no look.
    pub units: u64,
    pub skipped: u64,
    /// Lines in the others that hold the phrase, wanted or not.
    pub lines: u64,
    /// Units that somebody else must look at, the best first.
    pub left: Vec<Candidate>,
}

/// A unit that may hold the phrase, with the last moment in it.
pub(super) type Candidate = (Moment, u32);

/// A hit by its rank.
struct Kept(Hit);

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        self.0.rank == other.0.rank
    }
}
impl Eq for Kept {}
impl PartialOrd for Kept {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Kept {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.rank.cmp(&other.0.rank)
    }
}

struct Scan<'a, S> {
    stop: &'a dyn Fn() -> bool,
    file: &'a IndexFile<S>,
    words: &'a Words,
    wanted: Wanted,
    best: BinaryHeap<Reverse<Kept>>,
    lines: u64,
    folded: Folded,
    /// Bytes unpacked and folded.
    bytes: usize,
}

/// Reads `units`, the best first, until no other can give a better hit, `stop`
/// says so, or it was enough for one task.
pub(super) fn scan<S: Source>(
    file: &IndexFile<S>,
    words: &Words,
    wanted: Wanted,
    units: &[Candidate],
    stop: &dyn Fn() -> bool,
) -> Result<Gained> {
    let mut scan = Scan {
        stop,
        file,
        words,
        wanted,
        best: BinaryHeap::new(),
        lines: 0,
        folded: Folded::default(),
        bytes: 0,
    };
    let mut gained = Gained::default();
    for (at, (last, id)) in units.iter().enumerate() {
        let entry = file.entry(*id)?;
        let lines = u64::from(entry.before)..u64::from(entry.before) + u64::from(entry.lines);
        let rank = |at: Moment, line: u64, seq: u64| Rank {
            agrees: wanted.agreeing,
            at,
            uid: scan.uid(entry),
            file: wanted.file,
            line,
            seq,
        };
        // Nothing in it is better than the last hit, nor in those behind it.
        let best = rank(*last, lines.end, 0);
        if scan.bar().is_some_and(|bar| bar > best) {
            break;
        }
        // All of it belongs to the pages before.
        let least = rank(entry.first, lines.start, 0);
        if wanted.below.is_some_and(|below| below <= least) {
            gained.skipped += 1;
        } else if scan.bytes >= ENOUGH || !scan.look(*id)? {
            gained.left = units.get(at..).unwrap_or_default().to_vec();
            break;
        }
        gained.units += 1;
    }
    gained.lines = scan.lines;
    let kept = scan.best.into_sorted_vec();
    gained.hits = kept.into_iter().map(|Reverse(kept)| kept.0).collect();
    Ok(gained)
}

impl<S: Source> Scan<'_, S> {
    /// The rank that a hit must exceed to be of any use.
    fn bar(&self) -> Option<Rank> {
        let last = self.best.peek().map(|Reverse(kept)| kept.0.rank);
        let is_full = self.best.len() >= self.wanted.hits;
        last.filter(|_| is_full).max(self.wanted.above)
    }

    fn uid(&self, entry: &Entry) -> TerminalUid {
        let stream = self.file.streams().get(entry.stream as usize);
        stream.map_or(TerminalUid([0; 16]), |stream| stream.uid)
    }

    /// Unpacks a unit and folds it.
    fn open(&mut self, entry: &Entry, folded: &mut Folded) -> Result<Unit> {
        let unit = self.file.unit(entry)?;
        unit.fold(folded)?;
        let (unpacked, folded) = (entry.unpacked as usize, folded.text.len());
        // Characters that fold to many take longer.
        self.bytes += unpacked + folded + 4 * folded.saturating_sub(unpacked);
        Ok(unit)
    }

    /// Takes in the hits of a unit. No if it was stopped before.
    fn look(&mut self, id: u32) -> Result<bool> {
        if (self.stop)() {
            return Ok(false);
        }
        let file = self.file;
        let entry = file.entry(id)?;
        let mut folded = std::mem::take(&mut self.folded);
        let unit = self.open(entry, &mut folded)?;
        self.folded = folded;
        let words = self.words;
        let len = words.end.needle().len();
        // A match that ends in the lead belongs to the unit before.
        let from = (self.folded.own + 1).saturating_sub(len);
        let text = self.folded.text.as_bytes();
        if words.end.find(text.get(from..).ok_or(BAD)?).is_none() {
            return Ok(true);
        }
        let runs_in = unit.has_lead() && self.may_run_in(from);
        if !runs_in && words.whole.find(text).is_none() {
            return Ok(true);
        }
        let mut units = vec![(unit, std::mem::take(&mut self.folded))];
        if runs_in && !self.gather(id, &mut units)? {
            return Ok(false);
        }
        units.reverse();
        let passage = Passage::new(units)?;
        let mut matches = passage.matches(words)?;
        let stream = file.streams().get(entry.stream as usize).ok_or(BAD)?;
        let name = self.wanted.file;
        let rank = |found: &Match| Rank {
            agrees: found.agrees,
            at: found.at,
            uid: stream.uid,
            file: name,
            line: u64::from(entry.before) + found.line as u64,
            seq: found.seq,
        };
        let below = self.wanted.below;
        matches.retain(|found| below.is_none_or(|below| rank(found) < below));
        self.lines += matches.len() as u64;
        matches.retain(|found| found.agrees == self.wanted.agreeing);
        matches.sort_unstable_by_key(|found| Reverse(rank(found)));
        for found in matches {
            let rank = rank(&found);
            if self.bar().is_some_and(|bar| rank <= bar) {
                break;
            }
            let (text, matched, cut) = passage.show(&found);
            self.best.push(Reverse(Kept(Hit {
                rank,
                origin: stream.origin,
                until: found.until,
                text,
                found: matched,
                cut,
            })));
            if self.best.len() > self.wanted.hits {
                self.best.pop();
            }
        }
        Ok(true)
    }

    /// Whether a match can begin before the unit: its end is here, near enough to
    /// the start, and so is as much of it as this unit has.
    fn may_run_in(&self, mut from: usize) -> bool {
        let (whole, end) = (self.words.text.as_bytes(), &self.words.end);
        let text = self.folded.text.as_bytes();
        while let Some(at) = text.get(from..).and_then(|text| end.find(text)) {
            let to = from + at + end.needle().len();
            if to >= self.folded.own + whole.len() {
                return false;
            }
            let part = text.get(to.saturating_sub(whole.len())..to);
            if part.is_some_and(|part| whole.ends_with(part)) {
                return true;
            }
            from += at + 1;
        }
        false
    }

    /// Adds the units before one, the nearest first, as far back as a match that
    /// ends in it can begin. No if it was stopped before.
    fn gather(&mut self, id: u32, units: &mut Vec<(Unit, Folded)>) -> Result<bool> {
        let file = self.file;
        let mut entry = file.entry(id)?;
        let mut bytes = 0;
        for _ in 0..BACK {
            let Some(before) = file.before(entry) else {
                break;
            };
            if (self.stop)() {
                return Ok(false);
            }
            entry = file.entry(before)?;
            let mut folded = Folded::default();
            let unit = self.open(entry, &mut folded)?;
            let own = folded.text.get(folded.own..).unwrap_or_default();
            // A lead says that the text before runs on; the file may lie.
            if own.ends_with(END) {
                break;
            }
            bytes += own.len();
            let begins = own.contains(END) || !unit.has_lead();
            units.push((unit, folded));
            if begins || bytes >= self.words.text.len() {
                break;
            }
        }
        Ok(true)
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "scan_tests.rs"]
mod tests;
