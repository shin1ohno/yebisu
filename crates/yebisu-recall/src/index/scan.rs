//! Reading units of one file for the best hits.

use super::{
    BAD, Hit, IndexFile, Rank, Source,
    hit::{Match, Passage},
    marked::END,
    query::Words,
    unit::{Folded, Unit},
};
use crate::{Result, model::Moment};
use std::{cmp::Reverse, collections::BinaryHeap};

/// Units that a phrase is followed back through. Each holds 8 KiB of text or an
/// hour, so a phrase that runs on further is not one a person looks for.
const BACK: usize = 64;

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
    file: &'a IndexFile<S>,
    words: &'a Words,
    wanted: Wanted,
    best: BinaryHeap<Reverse<Kept>>,
    lines: u64,
    folded: Folded,
}

/// Reads `units`, the newest first, until no other can give a better hit.
pub(super) fn scan<S: Source>(
    file: &IndexFile<S>,
    words: &Words,
    wanted: Wanted,
    units: &[Candidate],
) -> Result<Gained> {
    let mut scan = Scan {
        file,
        words,
        wanted,
        best: BinaryHeap::new(),
        lines: 0,
        folded: Folded::default(),
    };
    let mut gained = Gained::default();
    for (last, id) in units {
        if scan
            .bar()
            .is_some_and(|bar| (bar.agrees, bar.at) > (wanted.agreeing, *last))
        {
            break;
        }
        gained.units += 1;
        let first = file.entry(*id)?.first;
        // All of it belongs to the pages before.
        let is_later = |below: Rank| below.agrees == wanted.agreeing && first > below.at;
        if wanted.below.is_some_and(is_later) {
            gained.skipped += 1;
        } else {
            scan.look(*id)?;
        }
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

    fn look(&mut self, id: u32) -> Result<()> {
        let file = self.file;
        let entry = file.entry(id)?;
        let unit = file.unit(entry)?;
        unit.fold(&mut self.folded);
        let len = self.words.end.needle().len();
        // A match that ends in the lead belongs to the unit before.
        let from = (self.folded.own + 1).saturating_sub(len);
        let text = self.folded.text.as_bytes().get(from..).ok_or(BAD)?;
        let Some(at) = self.words.end.find(text) else {
            return Ok(());
        };
        // The first match has the best chance to begin before the unit.
        let end = from + at + len;
        let runs_in = unit.has_lead() && end < self.folded.own + self.words.text.len();
        let mut units = vec![(unit, std::mem::take(&mut self.folded))];
        if runs_in {
            self.gather(id, &mut units)?;
        }
        units.reverse();
        let passage = Passage::new(units)?;
        let mut matches = passage.matches(&self.words.whole, self.words.signed.as_deref())?;
        let stream = file.streams().get(entry.stream as usize).ok_or(BAD)?;
        let rank = |found: &Match| Rank {
            agrees: found.agrees,
            at: found.at,
            seq: found.seq,
            uid: stream.uid,
            line: u64::from(entry.before) + found.line as u64,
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
        Ok(())
    }

    /// Adds the units before one, the nearest first, as far back as a match that
    /// ends in it can begin.
    fn gather(&self, id: u32, units: &mut Vec<(Unit, Folded)>) -> Result<()> {
        let file = self.file;
        let mut entry = file.entry(id)?;
        let mut bytes = 0;
        for _ in 0..BACK {
            let Some(before) = file.before(entry) else {
                break;
            };
            entry = file.entry(before)?;
            let unit = file.unit(entry)?;
            let mut folded = Folded::default();
            unit.fold(&mut folded);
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
        Ok(())
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "scan_tests.rs"]
mod tests;
