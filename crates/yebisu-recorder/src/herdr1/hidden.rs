//! Lines that were shown while the owner excluded a pane. They stay in Herdr's
//! history and on its screen when the exclusion ends, so each is remembered by
//! its place and its mark, and blanked wherever a recording would show it. The
//! same words below everything else are a new line, but where a program draws
//! something again they are the hidden one. A later run of the recorder knows
//! them by the [`VEIL`] in the recording.

use super::{
    history::Placed,
    ledger::{mark, marks},
    row::{Row, VEIL, cells, ink},
    snapshot::Snapshot,
};
use std::{collections::HashSet, sync::Arc};

/// Marks remembered from exclusions before the last one.
const MOST: usize = 200_000;

/// The rows of a recording after the last hidden one, if there is one.
pub fn after_veil(rows: &[String]) -> Option<&[String]> {
    let last = rows
        .iter()
        .rposition(|row| row.trim_end_matches(' ') == VEIL)?;
    Some(&rows[last + 1..])
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hidden {
    /// Line numbers from the start of the history, in order, and marks.
    lines: Vec<(usize, u64)>,
    /// The last line, which may have gone on since: characters of it.
    last: Option<(usize, String)>,
    /// The marks of every line that was hidden: a dialog that closes shows the
    /// lines behind it again.
    known: Arc<HashSet<u64>>,
}

/// What was there at the last look.
pub struct Seen {
    /// The number of the first line on the screen; the ones before it stay.
    pub from: usize,
    /// How many lines there were.
    pub lines: usize,
    /// Marks of the lines that the recording shows.
    pub shown: HashSet<u64>,
}

impl Hidden {
    /// Everything there is now, but not the lines in `public`: those were
    /// recorded before. `marks` are those of the lines of the snapshot, and
    /// `before` is what was hidden until now.
    pub fn all(snapshot: &Snapshot, marks: &[u64], public: &HashSet<u64>, before: &Self) -> Self {
        let hides = |mark: u64| mark != 0 && !public.contains(&mark);
        let lines = marks.iter().copied().enumerate();
        let lines: Vec<(usize, u64)> = lines.filter(|(_, mark)| hides(*mark)).collect();
        let last = lines
            .last()
            .filter(|(at, _)| at + 1 == marks.len())
            .and_then(|(at, _)| Some((*at, ink(snapshot.lines.get(*at)?.chars()).collect())));
        let mut known: HashSet<u64> = lines.iter().map(|(_, mark)| *mark).collect();
        if known.len() + before.known.len() <= MOST {
            known.extend(&*before.known);
        }
        let known = Arc::new(known);
        Self { lines, last, known }
    }

    /// Whether a line with this mark was ever hidden.
    pub fn knows(&self, mark: u64) -> bool {
        self.known.contains(&mark)
    }

    /// Nothing was ever hidden.
    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// Whether one of them is behind the first `above` lines.
    pub fn reaches_below(&self, above: usize) -> bool {
        self.lines.last().is_some_and(|(at, _)| *at >= above)
    }

    /// The same lines after the history lost its first `gone`.
    pub fn moved_up(&self, gone: usize) -> Self {
        let up = |at: usize| at.checked_sub(gone);
        let lines = self.lines.iter();
        Self {
            lines: lines
                .filter_map(|(at, mark)| Some((up(*at)?, *mark)))
                .collect(),
            last: self
                .last
                .as_ref()
                .and_then(|(at, text)| Some((up(*at)?, text.clone()))),
            known: Arc::clone(&self.known),
        }
    }

    /// Also hides the first `count` lines.
    pub fn and_first(mut self, count: usize, marks: &[u64]) -> Self {
        self.lines.retain(|(at, _)| *at >= count);
        let first = marks.iter().copied().take(count).enumerate();
        let first = first.filter(|(_, mark)| *mark != 0);
        self.lines = first.chain(self.lines).collect();
        let marks = self.lines.iter().map(|(_, mark)| *mark);
        self.known = Arc::new(self.known.iter().copied().chain(marks).collect());
        self
    }

    /// The same lines in a history that was drawn again.
    pub fn found_in(&self, marks: &[u64]) -> Self {
        let lines = marks.iter().copied().enumerate();
        Self {
            lines: lines.filter(|(_, mark)| self.knows(*mark)).collect(),
            last: None,
            known: Arc::clone(&self.known),
        }
    }

    /// The same lines on another screen, or on one that is being drawn again:
    /// a place there says nothing.
    pub fn anywhere(&self, snapshot: &Snapshot) -> Self {
        let known = !self.known.is_empty();
        let mut here = if known {
            self.found_in(&marks(&snapshot.lines))
        } else {
            self.clone()
        };
        here.last = self.ends_in(snapshot, 0);
        here
    }

    /// The same lines where a snapshot shows them now; `None` when nothing
    /// moved. `first` is the number of the snapshot's first line.
    pub fn follow(&self, snapshot: &Snapshot, first: usize, seen: &Seen) -> Option<Self> {
        if self.known.is_empty() {
            return None;
        }
        let from = seen.from.max(first);
        let start = self.lines.partition_point(|(at, _)| *at < from);
        let stands = |(at, was): &(usize, u64)| {
            let line = at
                .checked_sub(first)
                .and_then(|at| snapshot.lines.get(at))?;
            let last = self.last.as_ref().filter(|(last, _)| last == at);
            let grew = || last.is_some_and(|(_, start)| goes_on(line, start).is_some());
            (mark(line) == *was || grew()).then_some((*at, *was))
        };
        let standing: Vec<(usize, u64)> = self.lines[start..].iter().filter_map(stands).collect();
        let again = standing.len() < self.lines.len() - start;
        let mut lines = self.lines[..start].to_vec();
        for (at, line) in (first..).zip(&snapshot.lines).skip(from - first) {
            if let Ok(found) = standing.binary_search_by_key(&at, |(at, _)| *at) {
                lines.push(standing[found]);
                continue;
            }
            let mark = mark(line);
            if (again || at < seen.lines) && self.knows(mark) && !seen.shown.contains(&mark) {
                lines.push((at, mark));
            }
        }
        if !again && lines.len() == self.lines.len() {
            return None;
        }
        let last = self.last.clone();
        let stays = last.filter(|(at, start)| {
            let line = at.checked_sub(first).and_then(|at| snapshot.lines.get(at));
            line.is_some_and(|line| goes_on(line, start).is_some())
        });
        Some(Self {
            last: stays.or_else(|| self.ends_in(snapshot, first)),
            lines,
            known: Arc::clone(&self.known),
        })
    }

    /// The last hidden line in another place.
    fn ends_in(&self, snapshot: &Snapshot, first: usize) -> Option<(usize, String)> {
        let (_, start) = self.last.as_ref()?;
        let begins = |line: &String| goes_on(line, start).is_some();
        let at = snapshot.lines.iter().rposition(begins)?;
        Some((first + at, start.clone()))
    }

    /// Veils their rows. `first` is the number of the snapshot's first line.
    pub fn veil(&self, snapshot: &Snapshot, first: usize, rows: &mut [Placed]) {
        if self.lines.is_empty() {
            return;
        }
        // The line looked at last, and how many of its characters are hidden.
        let mut looked = None;
        for placed in rows {
            let hidden = match looked {
                Some((line, hidden)) if line == placed.line => hidden,
                _ => self.characters(snapshot, first, placed.line),
            };
            looked = Some((placed.line, hidden));
            match hidden {
                None => placed.row = Row::plain(VEIL, false),
                Some(hidden) => cover(&mut placed.row, hidden.saturating_sub(placed.before)),
            }
        }
    }

    /// How many characters of a line are hidden from its start; `None` for all.
    fn characters(&self, snapshot: &Snapshot, first: usize, line: usize) -> Option<usize> {
        let Some(text) = snapshot.lines.get(line) else {
            return Some(0);
        };
        let at = first + line;
        if self.lines.binary_search(&(at, mark(text))).is_ok() {
            return None;
        }
        let Some((_, start)) = self.last.as_ref().filter(|(last, _)| *last == at) else {
            return Some(0);
        };
        Some(goes_on(text, start).unwrap_or(0))
    }
}

/// How many characters of a line are hidden when it begins with `start`.
fn goes_on(line: &str, start: &str) -> Option<usize> {
    let count = start.chars().count();
    let grew = ink(line.chars()).take(count).eq(start.chars());
    grew.then_some(count)
}

/// Puts blanks in the place of a row's first characters.
fn cover(row: &mut Row, mut characters: usize) {
    for span in &mut row.spans {
        if characters == 0 {
            return;
        }
        let mut covered = String::with_capacity(span.text.len());
        for c in span.text.chars() {
            if characters == 0 || c.is_whitespace() {
                covered.push(c);
            } else {
                characters -= 1;
                covered.extend(std::iter::repeat_n(' ', cells(c)));
            }
        }
        span.text = covered;
    }
}

#[cfg(test)]
#[path = "hidden_tests.rs"]
mod tests;
