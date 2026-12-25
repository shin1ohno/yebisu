//! An emulator that nothing is given to for a while. Its cells are nearly all of
//! its memory, 24 bytes each and 1.2 MB for the two screens of 200x120, and most
//! of them are blank or go on from the one before.

use super::{Observer, Pen, Tap, marks, offset_and_pen};
use alacritty_terminal::{
    grid::{Dimensions, Grid, Row},
    index::Line,
    term::cell::{Cell, Flags},
    vte::ansi::Color,
};

/// Equal cells next to each other that are worth a run of their own.
const MIN_SAME: usize = 4;

/// A [`Tap`] that takes little memory. [`wake`](Self::wake) gives it back as it
/// was, to the last cell.
pub struct Resting<O: Observer> {
    tap: Tap<O>,
    /// The rows of the screen that shows, and of the primary one if that is
    /// another; histories first. A hidden alternate screen is blank.
    shown: Vec<Packed>,
    primary: Vec<Packed>,
    /// The size of the screens.
    cols: usize,
    rows: usize,
}

/// One row.
#[derive(Debug, Default)]
struct Packed {
    text: Box<str>,
    runs: Box<[Run]>,
}

/// Characters next to each other that have the rest of their cells in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// All cells are the same.
    Same,
    /// Only the characters differ.
    Text,
    /// And each was drawn by the bytes after those of the one before.
    Origins,
}

#[derive(Debug, Clone)]
struct Run {
    /// Characters; a wide one has two cells.
    count: u16,
    kind: Kind,
    /// The first cell, and how many cells each character takes.
    first: Cell,
    width: u8,
}

impl<O: Observer> Tap<O> {
    /// Gives the memory of the cells back until somebody needs them.
    pub fn rest(mut self) -> Resting<O> {
        let (cols, rows) = (self.cols(), self.rows());
        let shown = pack(self.term.grid_mut());
        let mut primary = Vec::new();
        if self.alternate() {
            self.patch_hidden(|grid| primary = pack(grid));
        } else {
            self.patch_hidden(|grid| replace(grid, 1, 1));
        }
        Resting {
            tap: self,
            shown,
            primary,
            cols,
            rows,
        }
    }

    /// Changes the screen that does not show, whatever the other one is.
    fn patch_hidden(&mut self, change: impl FnOnce(&mut Grid<Cell>)) {
        let shown = std::mem::replace(self.term.grid_mut(), Grid::new(1, 1, 0));
        if self.alternate() {
            self.patch_primary(change);
        } else {
            self.patch_alternate(change);
        }
        *self.term.grid_mut() = shown;
    }
}

impl<O: Observer> Resting<O> {
    pub fn wake(self) -> Tap<O> {
        let mut tap = self.tap;
        unpack(tap.term.grid_mut(), &self.shown);
        if tap.alternate() {
            tap.patch_hidden(|grid| unpack(grid, &self.primary));
        } else {
            tap.patch_hidden(|grid| replace(grid, self.rows, self.cols));
        }
        tap
    }
}

/// Puts a blank screen of another size in the place of a blank one.
fn replace(grid: &mut Grid<Cell>, rows: usize, cols: usize) {
    let mut blank = Grid::new(rows, cols, 0);
    blank.cursor = grid.cursor.clone();
    blank.saved_cursor = grid.saved_cursor.clone();
    *grid = blank;
}

fn lines(grid: &Grid<Cell>) -> impl Iterator<Item = Line> + use<> {
    (-(grid.history_size() as i32)..grid.screen_lines() as i32).map(Line)
}

/// Takes the rows out of `grid`; nobody may look at it until they are back.
fn pack(grid: &mut Grid<Cell>) -> Vec<Packed> {
    lines(grid)
        .map(|line| {
            let row = std::mem::take(&mut grid[line]);
            Packed::new(&row[..])
        })
        .collect()
}

fn unpack(grid: &mut Grid<Cell>, rows: &[Packed]) {
    for (line, row) in lines(grid).zip(rows) {
        let cells = row.cells();
        let printed = cells.len();
        grid[line] = Row::from_vec(cells, printed);
    }
}

/// The second cell of a wide character.
fn second(cell: &Cell) -> Option<Cell> {
    let flags = cell.flags;
    flags.contains(Flags::WIDE_CHAR).then(|| Cell {
        c: ' ',
        flags: flags.difference(Flags::WIDE_CHAR) | Flags::WIDE_CHAR_SPACER,
        ..cell.clone()
    })
}

/// Where the next character's origin would be, if `cell` has one.
fn next_origin(cell: &Cell) -> Option<(u64, Pen)> {
    let (Color::Spec(high), Color::Spec(low)) = (cell.fg, cell.bg) else {
        return None;
    };
    let (origin, pen) = offset_and_pen(high, low);
    Some((origin + cell.c.len_utf8() as u64, pen))
}

/// How `next` goes on from `cell`, the characters aside.
fn relation(cell: &Cell, next: &Cell) -> Option<Kind> {
    if cell.flags != next.flags || cell.extra != next.extra {
        return None;
    }
    if (cell.fg, cell.bg) == (next.fg, next.bg) {
        return Some(Kind::Text);
    }
    let (origin, pen) = next_origin(cell)?;
    (marks(origin, pen) == (next.fg, next.bg)).then_some(Kind::Origins)
}

impl Packed {
    fn new(cells: &[Cell]) -> Self {
        let (mut text, mut runs) = (String::new(), Vec::new());
        let mut at = 0;
        while let Some(first) = cells.get(at) {
            let same = cells[at..].iter().take_while(|cell| *cell == first);
            let same = same.take(usize::from(u16::MAX)).count();
            if same >= MIN_SAME {
                runs.push(Run {
                    count: same as u16,
                    kind: Kind::Same,
                    first: first.clone(),
                    width: 1,
                });
                at += same;
                continue;
            }
            let is_wide = second(first).is_some_and(|other| cells.get(at + 1) == Some(&other));
            let width = 1 + usize::from(is_wide);
            let (mut kind, mut count, mut last) = (None, 1_u16, first);
            text.push(first.c);
            at += width;
            while let Some(next) = cells.get(at)
                && count < u16::MAX
                && let Some(how) = relation(last, next)
                && *kind.get_or_insert(how) == how
                && (!is_wide || second(next).as_ref() == cells.get(at + 1))
                && !cells[at..].starts_with(&[next.clone(), next.clone(), next.clone()])
            {
                text.push(next.c);
                (count, last) = (count + 1, next);
                at += width;
            }
            runs.push(Run {
                count,
                kind: kind.unwrap_or(Kind::Text),
                first: first.clone(),
                width: width as u8,
            });
        }
        Self {
            text: text.into(),
            runs: runs.into(),
        }
    }

    fn cells(&self) -> Vec<Cell> {
        let length = self.runs.iter();
        let length = length.map(|run| usize::from(run.count) * usize::from(run.width));
        let mut cells = Vec::with_capacity(length.sum());
        let mut text = self.text.chars();
        for run in &self.runs {
            let mut cell = run.first.clone();
            if run.kind == Kind::Same {
                cells.extend(std::iter::repeat_n(cell, usize::from(run.count)));
                continue;
            }
            for (at, character) in text.by_ref().take(usize::from(run.count)).enumerate() {
                if at > 0
                    && run.kind == Kind::Origins
                    && let Some((origin, pen)) = next_origin(&cell)
                {
                    (cell.fg, cell.bg) = marks(origin, pen);
                }
                cell.c = character;
                cells.push(cell.clone());
                if run.width == 2 {
                    cells.extend(second(&cell));
                }
            }
        }
        cells
    }
}

#[cfg(test)]
#[path = "rest_tests.rs"]
mod tests;
