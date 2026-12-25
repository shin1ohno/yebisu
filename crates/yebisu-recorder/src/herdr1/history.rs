//! What is new in a history: the rows after the last ones known. The ones
//! known are found by their place, and [`super::ledger`] compares the rest.

use super::{
    ledger::{are_alike, marks},
    row::{Row, cells, fold, ink},
    snapshot::{Snapshot, height},
};

/// Rows of history read again at every look.
const KEPT_ROWS: u64 = 80;

/// The last lines above the screen that the recording holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tail {
    lines: Vec<String>,
    /// The last line goes on on the screen.
    open: bool,
    /// The absolute row after the last stored one.
    base: u64,
    rows: u64,
    /// They end as they begin: their place alone does not tell that none was
    /// dropped before them.
    alike: bool,
}

/// Where new text starts in a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub line: usize,
    /// Bytes of that line that are stored already.
    pub skip: usize,
}

/// What of a snapshot is not recorded; the screen always counts as new.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum New {
    /// Everything from there on.
    After(Place),
    /// These lines above the screen.
    Lines(Vec<usize>),
}

/// The start of a history.
pub const TOP: Place = Place { line: 0, skip: 0 };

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
            alike: are_alike(&marks(&kept)),
            lines: kept,
            open,
            base: snapshot.base,
            rows,
        }
    }

    pub fn is_alike(&self) -> bool {
        self.alike
    }

    /// Kept lines that are wholly above the screen.
    pub fn whole_lines(&self) -> usize {
        self.lines.len() - usize::from(self.open)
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

    /// Whether the kept lines are the first of the snapshot.
    fn stands_first(&self, snapshot: &Snapshot) -> bool {
        let lines = snapshot.lines.get(..self.lines.len());
        lines.is_some_and(|here| {
            here.iter()
                .enumerate()
                .all(|(at, line)| self.agrees(at, line))
        })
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

/// A row and the line of the snapshot it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub line: usize,
    /// Characters of that line before this row, blanks left out.
    pub before: usize,
    pub row: Row,
}

/// The rows that are new: what scrolled out since, then the screen.
pub fn rows_new(snapshot: &Snapshot, new: &New) -> Vec<Placed> {
    let mut rows = Vec::new();
    let mut take = |at: usize, skip: usize| {
        let Some(line) = snapshot.lines.get(at) else {
            return;
        };
        let whole = at < snapshot.above;
        let end = if whole { line.len() } else { snapshot.open };
        let part = line.get(skip..end).unwrap_or("");
        if whole || !part.is_empty() {
            let before = line.get(..skip).unwrap_or("");
            push((before, part), snapshot.cols, at, &mut rows);
            if !whole {
                goes_on(rows.last_mut(), snapshot);
            }
        }
    };
    let end = snapshot.above + usize::from(snapshot.open > 0);
    match new {
        New::After(place) => {
            for at in place.line..end {
                take(at, if at == place.line { place.skip } else { 0 });
            }
        }
        New::Lines(lines) => {
            for at in lines.iter().copied().filter(|at| *at < end) {
                take(at, 0);
            }
        }
    }
    let open = snapshot.lines.get(snapshot.above);
    let open = open
        .and_then(|line| line.get(..snapshot.open))
        .unwrap_or("");
    let (mut last, mut before) = (snapshot.above, ink(open.chars()).count());
    for (at, row) in snapshot.screen.iter().enumerate() {
        let line = *snapshot.owners.get(at).unwrap_or(&snapshot.lines.len());
        if line != last {
            (last, before) = (line, 0);
        }
        let row = row.clone();
        let characters = ink(row.chars()).count();
        rows.push(Placed { line, before, row });
        before += characters;
    }
    rows
}

/// Adds the rows of a part of a line; `before` is what comes before it.
fn push((before, part): (&str, &str), cols: u16, line: usize, rows: &mut Vec<Placed>) {
    let mut before = ink(before.chars()).count();
    let parts = fold(part, cols);
    let last = parts.len() - 1;
    for (at, part) in parts.into_iter().enumerate() {
        let row = Row::plain(part, at < last);
        rows.push(Placed { line, before, row });
        before += ink(part.chars()).count();
    }
}

/// Marks the last row above the screen as wrapping into the first row on it,
/// when the replaying emulator can do the same.
fn goes_on(row: Option<&mut Placed>, snapshot: &Snapshot) {
    let first = snapshot.screen.first().and_then(|row| row.chars().next());
    if let Some(Placed { row, .. }) = row {
        row.wrapped = first.map_or(0, cells) > 0 && row.width() <= usize::from(snapshot.cols);
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
