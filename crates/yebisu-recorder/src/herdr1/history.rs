//! Finding the last lines known in a pane's history, so that what follows
//! them is new and nothing between is missing.

use super::{
    row::{Row, cells, fold},
    snapshot::{Snapshot, height},
};

/// Rows of history kept to be found again.
const KEPT_ROWS: u64 = 80;
/// Lines that have to be found for the history to count as continuous.
const PROOF: usize = 5;

/// The last lines above the screen that the recording holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tail {
    lines: Vec<String>,
    /// The last line goes on on the screen.
    open: bool,
    /// The absolute row after the last stored one.
    base: u64,
    rows: u64,
    /// These are all the lines the history had.
    all: bool,
}

/// Where new text starts in a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub line: usize,
    /// Bytes of that line that are stored already.
    pub skip: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    One(Place),
    /// The same lines stand in several places; this is the last.
    Several(Place),
    Nowhere,
}

impl Tail {
    pub fn of(snapshot: &Snapshot) -> Self {
        let open = snapshot.open > 0;
        let mut kept: Vec<String> = Vec::new();
        let mut rows = 0;
        if open {
            let line = &snapshot.lines[snapshot.above][..snapshot.open];
            rows += height(line, snapshot.cols);
            kept.push(line.to_owned());
        }
        let first = usize::from(snapshot.cut);
        let mut at = snapshot.above;
        while at > first && rows < KEPT_ROWS {
            at -= 1;
            rows += height(&snapshot.lines[at], snapshot.cols);
            kept.push(snapshot.lines[at].clone());
        }
        kept.reverse();
        Self {
            lines: kept,
            open,
            base: snapshot.base,
            rows,
            all: at == 0 && snapshot.whole && !snapshot.cut,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The absolute row after the last stored one.
    pub fn base(&self) -> u64 {
        self.base
    }

    /// The row where the kept lines start, as long as nothing moved.
    pub fn start(&self) -> u64 {
        self.base.saturating_sub(self.rows)
    }

    /// Looks where the kept lines stood; `None` when something moved.
    pub fn in_place(&self, snapshot: &Snapshot) -> Option<Place> {
        self.stands_first(snapshot)
            .then(|| self.after(self.lines.len()))
    }

    /// Looks for the kept lines anywhere. A place counts when every kept line
    /// that the snapshot reaches is there: history does not change, so a
    /// place where only the last few agree is another one.
    pub fn search(&self, snapshot: &Snapshot) -> Found {
        if self.is_empty() {
            return Found::One(Place { line: 0, skip: 0 });
        }
        if self.all && snapshot.whole && !snapshot.cut && self.stands_first(snapshot) {
            return Found::One(self.after(self.lines.len()));
        }
        let mut found = Found::Nowhere;
        for end in 1..=snapshot.lines.len() {
            if !self.ends_at(&snapshot.lines[..end]) {
                continue;
            }
            let place = self.after(end);
            found = match found {
                Found::Nowhere => Found::One(place),
                _ => Found::Several(place),
            };
        }
        found
    }

    /// Whether the kept lines are the first of the snapshot.
    fn stands_first(&self, snapshot: &Snapshot) -> bool {
        let lines = snapshot.lines.get(..self.lines.len());
        lines.is_some_and(|here| {
            here.iter()
                .enumerate()
                .all(|(at, line)| self.agrees(at, line))
        })
    }

    /// Whether `lines`, a snapshot up to some line, ends with the kept ones,
    /// or with as many of them as it has if that is proof enough.
    fn ends_at(&self, lines: &[String]) -> bool {
        let count = lines.len().min(self.lines.len());
        let skipped = self.lines.len() - count;
        let here = &lines[lines.len() - count..];
        let mut whole = 0;
        for (at, line) in here.iter().enumerate().rev() {
            if self.agrees(skipped + at, line) {
                whole += 1;
            } else if at > 0
                || count < lines.len()
                || !self.lines[skipped].ends_with(line.trim_end())
            {
                return false;
            }
            // Otherwise it is the first line the pane still has, which lost
            // its beginning when older rows were dropped.
        }
        whole >= PROOF.min(self.lines.len())
    }

    fn agrees(&self, at: usize, line: &str) -> bool {
        let kept = &self.lines[at];
        if self.open && at + 1 == self.lines.len() {
            line.starts_with(kept.as_str())
        } else {
            kept.trim_end() == line.trim_end()
        }
    }

    fn after(&self, end: usize) -> Place {
        match self.lines.last() {
            Some(last) if self.open => Place {
                line: end - 1,
                skip: last.len(),
            },
            _ => Place { line: end, skip: 0 },
        }
    }
}

/// The rows that follow `place`: what scrolled out since, then the screen.
pub fn rows_after(snapshot: &Snapshot, place: Place) -> Vec<Row> {
    let mut rows = Vec::new();
    for (at, line) in snapshot
        .lines
        .iter()
        .enumerate()
        .take(snapshot.above)
        .skip(place.line)
    {
        let skip = if at == place.line { place.skip } else { 0 };
        push(line.get(skip..).unwrap_or(""), snapshot.cols, &mut rows);
    }
    if snapshot.open > 0 && place.line <= snapshot.above {
        let skip = if place.line == snapshot.above {
            place.skip
        } else {
            0
        };
        let line = &snapshot.lines[snapshot.above];
        if let Some(part) = line
            .get(skip..snapshot.open)
            .filter(|part| !part.is_empty())
        {
            push(part, snapshot.cols, &mut rows);
            goes_on(rows.last_mut(), snapshot);
        }
    }
    rows.extend(snapshot.screen.iter().cloned());
    rows
}

fn push(line: &str, cols: u16, rows: &mut Vec<Row>) {
    let parts = fold(line, cols);
    let last = parts.len() - 1;
    for (at, part) in parts.into_iter().enumerate() {
        rows.push(Row::plain(part, at < last));
    }
}

/// Marks the last row above the screen as wrapping into the first row on it,
/// when the replaying emulator can do the same.
fn goes_on(row: Option<&mut Row>, snapshot: &Snapshot) {
    let first = snapshot.screen.first().and_then(|row| row.chars().next());
    if let Some(row) = row {
        row.wrapped = first.map_or(0, cells) > 0 && row.width() <= usize::from(snapshot.cols);
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
