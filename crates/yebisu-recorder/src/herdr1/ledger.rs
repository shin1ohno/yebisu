//! Which lines the recording has of a history, as one number for each. The end
//! of a history says only that something follows it: a program that clears its
//! output and draws it again may change any line of it, and leave the last ones
//! and the height as they were.

use super::{history::Place, row::ink, snapshot::Snapshot};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

/// Lines with words that have to agree before a history counts as the same.
pub const PROOF: usize = 5;
/// The mark of a line that shows nothing.
const BLANK: u64 = 0;

/// The lines above the screen as they were recorded, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ledger {
    marks: Vec<u64>,
    /// What is above the screen of the line after them.
    open: Option<String>,
    /// Characters of all of it, blanks left out.
    ink: u64,
}

/// How a history compares with the recorded one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Met {
    /// It is the same and goes on from there.
    Goes(Place),
    /// It is the end of the same and goes on from there.
    Dropped { place: Place, gone: usize },
    /// The same, but lines are so alike that nobody can tell how many of the
    /// ones after the place are new.
    Perhaps { place: Place, gone: usize },
    /// It is a beginning of the same: cleared, and not drawn to its end again.
    Begins,
    /// Another one that has much of the old one. These lines above the screen
    /// are not recorded.
    Redrawn(Vec<usize>),
    /// Another one.
    Other,
}

/// One number for the words of a line; blanks do not count, because wrapping
/// changes them.
pub fn mark(line: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    let mut words = 0;
    for c in ink(line.chars()) {
        c.hash(&mut hash);
        words += 1;
    }
    if words == 0 {
        BLANK
    } else {
        hash.finish().max(1)
    }
}

pub fn marks(lines: &[String]) -> Vec<u64> {
    lines.iter().map(|line| mark(line)).collect()
}

fn inked(line: &str) -> u64 {
    ink(line.chars()).count() as u64
}

fn with_words(marks: &[u64]) -> usize {
    marks.iter().filter(|mark| **mark != BLANK).count()
}

impl Ledger {
    /// `marks` are those of all lines of the snapshot.
    pub fn of(snapshot: &Snapshot, marks: &[u64]) -> Self {
        let above = snapshot.above.min(marks.len());
        Self {
            marks: marks[..above].to_vec(),
            open: opened(snapshot),
            ink: snapshot.lines[..above].iter().map(|line| inked(line)).sum(),
        }
    }

    /// What follows in a snapshot whose first `known` lines are the last ones
    /// of a ledger.
    pub fn after_lines(snapshot: &Snapshot, known: usize) -> Self {
        let new = snapshot.lines.get(known..snapshot.above).unwrap_or(&[]);
        Self {
            marks: marks(new),
            open: opened(snapshot),
            ink: new.iter().map(|line| inked(line)).sum(),
        }
    }

    pub fn append(&mut self, more: Self) {
        self.marks.extend(more.marks);
        self.open = more.open;
        self.ink += more.ink;
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty() && self.open.is_none()
    }

    /// Lines wholly above the screen.
    pub fn len(&self) -> usize {
        self.marks.len()
    }

    pub fn ink(&self) -> u64 {
        self.ink
    }

    pub fn marks(&self) -> &[u64] {
        &self.marks
    }

    /// Whether enough of it has words to tell it from any other one.
    pub fn is_proof(&self) -> bool {
        with_words(&self.marks) >= PROOF
    }

    /// Compares it with a whole history, whose lines have these marks.
    /// `may_drop`: Herdr may have dropped the oldest lines.
    pub fn meet(&self, snapshot: &Snapshot, marks: &[u64], may_drop: bool) -> Met {
        let known = self.marks.len();
        if marks.get(..known) == Some(&self.marks[..])
            && let Some(place) = self.after(snapshot, known)
        {
            // Lines that are all alike stand there whatever was dropped.
            let found = may_drop.then(|| self.dropped(snapshot, marks)).flatten();
            return match found {
                Some(Met::Perhaps { .. }) => Met::Perhaps { place, gone: 0 },
                _ => Met::Goes(place),
            };
        }
        let above = &marks[..snapshot.above.min(marks.len())];
        if above.len() < known && above == &self.marks[..above.len()] {
            return Met::Begins;
        }
        if may_drop && let Some(met) = self.dropped(snapshot, marks) {
            return met;
        }
        self.redrawn(snapshot, marks, above)
    }

    /// Where a snapshot goes on after its first `lines` lines, if the line
    /// that was partly above the screen is there too.
    fn after(&self, snapshot: &Snapshot, lines: usize) -> Option<Place> {
        let skip = match &self.open {
            None => 0,
            Some(open) => {
                let line = snapshot.lines.get(lines)?;
                line.starts_with(open.as_str()).then_some(open.len())?
            }
        };
        Some(Place { line: lines, skip })
    }

    /// Looks for the most of its last lines that the history starts with. The
    /// first line there is may have lost its beginning, so it proves nothing.
    fn dropped(&self, snapshot: &Snapshot, marks: &[u64]) -> Option<Met> {
        let theirs = marks.get(1..)?;
        let borders = borders(theirs);
        let mut agreed = 0;
        for mark in &self.marks {
            while agreed > 0 && theirs.get(agreed) != Some(mark) {
                agreed = borders[agreed - 1];
            }
            agreed += usize::from(theirs.get(agreed) == Some(mark));
        }
        let mut words = 0;
        let least = theirs.iter().position(|mark| {
            words += usize::from(*mark != BLANK);
            words == PROOF
        })?;
        let mut found = None;
        while agreed > least {
            if let Some(place) = self.after(snapshot, agreed + 1) {
                let gone = self.marks.len().saturating_sub(agreed + 1);
                match found {
                    None => found = Some((place, gone)),
                    // Fewer of them stand there as well.
                    Some((place, gone)) => return Some(Met::Perhaps { place, gone }),
                }
            }
            agreed = borders[agreed - 1];
        }
        found.map(|(place, gone)| Met::Dropped { place, gone })
    }

    fn redrawn(&self, snapshot: &Snapshot, marks: &[u64], above: &[u64]) -> Met {
        let mut left: HashMap<u64, usize> = HashMap::new();
        for mark in &self.marks {
            *left.entry(*mark).or_default() += 1;
        }
        let mut known = |mark: u64| {
            let count = left.get_mut(&mark).filter(|count| **count > 0);
            count.map(|count| *count -= 1).is_some()
        };
        let (mut fresh, mut old) = (Vec::new(), 0);
        for (at, mark) in above.iter().enumerate() {
            let last = fresh.last().is_some_and(|last| last + 1 == at);
            if *mark == BLANK {
                // A blank line belongs to the one before it.
                if last {
                    fresh.push(at);
                }
            } else if known(*mark) {
                old += 1;
            } else {
                fresh.push(at);
            }
        }
        if old < PROOF || old * 2 < with_words(above) {
            return Met::Other;
        }
        if snapshot.open > 0 && marks.get(above.len()).is_some_and(|mark| !known(*mark)) {
            fresh.push(above.len());
        }
        Met::Redrawn(fresh)
    }
}

fn opened(snapshot: &Snapshot) -> Option<String> {
    let line = snapshot.lines.get(snapshot.above)?;
    let open = line.get(..snapshot.open)?;
    (!open.is_empty()).then(|| open.to_owned())
}

/// Whether lines end as they begin, so that they may stand in two places.
pub fn are_alike(marks: &[u64]) -> bool {
    let border = borders(marks).last().copied().unwrap_or(0);
    with_words(&marks[..border]) >= PROOF
}

/// For every beginning of `marks`, how long the longest other beginning is that
/// it ends with (Knuth, Morris and Pratt): one pass finds an overlap, however
/// alike the lines are.
fn borders(marks: &[u64]) -> Vec<usize> {
    let mut borders = vec![0; marks.len()];
    let mut length = 0;
    for at in 1..marks.len() {
        while length > 0 && marks[at] != marks[length] {
            length = borders[length - 1];
        }
        length += usize::from(marks[at] == marks[length]);
        borders[at] = length;
    }
    borders
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
