//! Where typing goes: the caret, and the grey suggestion after it.

use crate::screens::{BLANK, Cell, Row, State};
use std::sync::Arc;
use yebisu_predict::{Cursor, Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub x: u16,
    pub y: u16,
    /// The terminal's own cursor, not a cell the program painted.
    pub hardware: bool,
}

/// Columns of the glyphs that are alone in reverse video: a caret a program
/// draws itself is one glyph; a selected row or a status bar is a run.
pub fn lone_reversed(cells: &[Cell]) -> Vec<u16> {
    let mut found = Vec::new();
    let mut x = 0;
    while x < cells.len() {
        if !cells[x].style.reversed() {
            x += 1;
            continue;
        }
        let start = x;
        while x < cells.len() && cells[x].style.reversed() {
            x += 1;
        }
        let glyphs = cells[start..x].iter().filter(|cell| !cell.spacer).count();
        if glyphs == 1
            && let Ok(start) = u16::try_from(start)
        {
            found.push(start);
        }
    }
    found
}

/// Columns of the glyphs that stand out from both neighbours: a program can
/// draw its caret in explicit colours instead of reverse video. The rule of
/// the engine (`Grid::stands_out`).
pub fn painted(cells: &[Cell]) -> Vec<u16> {
    let stands_out = |x: usize| {
        let style = cells[x].style;
        let wide = cells.get(x + 1).is_some_and(|cell| cell.spacer);
        let sides = [x.checked_sub(1), Some(x + if wide { 2 } else { 1 })];
        let unlike = |x: Option<usize>| {
            x.and_then(|x| cells.get(x)).is_none_or(|cell| {
                cell.style.reversed() != style.reversed() || cell.style.bg != style.bg
            })
        };
        !cells[x].spacer && (style.reversed() || style.bg != 0) && sides.into_iter().all(unlike)
    };
    (0..cells.len())
        .filter(|&x| stands_out(x))
        .filter_map(|x| u16::try_from(x).ok())
        .collect()
}

/// The hardware cursor, or what a program draws when it hides the cursor: the
/// glyph that stands out under the hidden cursor; else a lone glyph in
/// reverse video, of several the one closest to the caret before or the
/// lowest; else the only cell on the screen with a background of its own.
pub fn detect(rows: &[Arc<Row>], cursor: Option<Cursor>, previous: Option<Caret>) -> Option<Caret> {
    let caret = |x, y| Caret {
        x,
        y,
        hardware: false,
    };
    if let Some(cursor) = cursor {
        let caret = Caret {
            hardware: cursor.visible,
            ..caret(cursor.x, cursor.y)
        };
        let parked = rows
            .get(usize::from(caret.y))
            .is_some_and(|row| row.reversed.contains(&caret.x) || row.painted.contains(&caret.x));
        if cursor.visible || parked {
            return Some(caret);
        }
    }
    let near = |caret: &Caret| match previous {
        Some(Caret { x, y, .. }) => {
            u32::from(caret.y.abs_diff(y)) * 10_000 + u32::from(caret.x.abs_diff(x))
        }
        None => u32::from(u16::MAX - caret.y),
    };
    let rows = || (0..).zip(rows);
    let reversed = rows().flat_map(|(y, row)| row.reversed.iter().map(move |&x| caret(x, y)));
    if let Some(caret) = reversed.min_by_key(near) {
        return Some(caret);
    }
    let mut painted = rows().flat_map(|(y, row)| {
        let own = |x: &&u16| !row.cells[usize::from(**x)].style.reversed();
        row.painted.iter().filter(own).map(move |&x| caret(x, y))
    });
    match (painted.next(), painted.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// Greys that shells and prompts use for text that is not typed: bright
/// black, the 256-color grey ramp and RGB greys of middle brightness.
fn grey(fg: u32) -> bool {
    match fg >> 24 {
        0 => fg & 0xff == 9,
        1 => matches!(fg & 0xff, 8 | 59 | 102 | 145 | 232..=251),
        2 => {
            let parts = [fg >> 16 & 0xff, fg >> 8 & 0xff, fg & 0xff];
            let low = parts.into_iter().min().unwrap_or(0);
            let high = parts.into_iter().max().unwrap_or(0);
            high - low <= 24 && (48..=192).contains(&((low + high) / 2))
        }
        _ => false,
    }
}

/// Whether a cell after the caret is a suggestion or a placeholder: dim, or
/// grey while the text before the caret (`typed`) is not that grey.
pub fn suggested(style: Style, typed: u32) -> bool {
    style.dim() || (grey(style.fg) && style.fg != typed)
}

/// The caret's row as it is compared: looks, with suggestions blank. The
/// caret's own cell is one when what follows it is (a program puts its caret
/// on the first letter of a placeholder).
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    cells: &'a [Cell],
    caret: usize,
    typed: u32,
    /// The caret's cell belongs to the suggestion after it.
    on_suggestion: bool,
}

impl<'a> Line<'a> {
    pub fn new(cells: &'a [Cell], caret: Caret) -> Self {
        let x = usize::from(caret.x);
        let typed = cells[..x.min(cells.len())]
            .iter()
            .rev()
            .find(|cell| cell.look != BLANK)
            .map_or(0, |cell| cell.style.fg);
        let on_suggestion = cells
            .get(x + 1..)
            .into_iter()
            .flatten()
            .find(|cell| !cell.spacer)
            .is_some_and(|cell| cell.look != BLANK && suggested(cell.style, typed));
        Self {
            cells,
            caret: x,
            typed,
            on_suggestion: on_suggestion && !caret.hardware,
        }
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The color of the text before the caret.
    pub fn typed(&self) -> u32 {
        self.typed
    }

    pub fn is_suggestion(&self, x: usize) -> bool {
        let Some(cell) = self.cells.get(x) else {
            return false;
        };
        cell.look != BLANK
            && x >= self.caret
            && (suggested(cell.style, self.typed) || (x == self.caret && self.on_suggestion))
    }

    /// The look of column `x` with suggestions blank.
    pub fn look(&self, x: usize) -> u32 {
        if self.is_suggestion(x) {
            return BLANK;
        }
        self.cells.get(x).map_or(BLANK, |cell| cell.look)
    }

    /// The look of column `x` as it is.
    pub fn raw(&self, x: usize) -> u32 {
        self.cells.get(x).map_or(BLANK, |cell| cell.look)
    }

    /// The same symbols, where a suggestion on either side is as good as
    /// nothing.
    pub fn same(&self, other: &Line<'_>) -> bool {
        (0..self.len().max(other.len()))
            .all(|x| self.raw(x) == other.raw(x) || self.look(x) == other.look(x))
    }
}

impl State {
    pub fn caret_line(&self) -> Option<Line<'_>> {
        let (row, caret) = self.line()?;
        Some(Line::new(&row.cells, caret))
    }
}

/// Whether the input line looks the same: the caret's column and its row.
pub fn same_line(a: &State, b: &State) -> bool {
    let (Some((row_a, caret_a)), Some((row_b, caret_b))) = (a.line(), b.line()) else {
        return false;
    };
    caret_a.x == caret_b.x
        && (std::ptr::eq(row_a, row_b)
            || Line::new(&row_a.cells, caret_a).same(&Line::new(&row_b.cells, caret_b)))
}

#[cfg(test)]
#[path = "caret_tests.rs"]
mod tests;
