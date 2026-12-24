//! Reads the line that is typed on where the terminal's own marks do not
//! tell its rows: an editor that rewrites a full row takes them away.

use crate::{
    field::{Field, Found, Wrap, find, read, wrapped},
    grid::{Caret, Grid},
    line::Glyph,
    shell::Editor,
};

/// Rows of one line that are looked at.
const MAX_ROWS: u16 = 12;

/// The caret's line. `prompt`: what the line that is locked begins with, and
/// the rows it takes.
pub(crate) fn find_line(
    grid: &Grid,
    caret: Caret,
    editor: Option<Editor>,
    prompt: Option<(&[Glyph], u16)>,
) -> Option<Found> {
    let found = find(grid, caret)?;
    if found.field.wrap != Wrap::Char {
        return Some(found);
    }
    let found = if editor == Some(Editor::Pyrepl) {
        slashed(grid, caret, found)?
    } else {
        found
    };
    let Some((prompt, rows)) = prompt.filter(|(prompt, _)| !prompt.is_empty()) else {
        return Some(found);
    };
    let starts = |y: u16| {
        let mut x = 0;
        prompt.iter().all(|glyph| {
            let here = grid.slot(x, y).is_some_and(|slot| slot.sym == glyph.sym);
            x += u16::from(glyph.width);
            here
        })
    };
    let full = |y: u16| wrapped(grid, y) || !grid.blank(found.field.right.saturating_sub(1), y);
    let mut top = found.field.top;
    let mut all_full = true;
    while !starts(top) {
        let above = top.checked_sub(1);
        let Some(above) = above.filter(|above| caret.y - above < MAX_ROWS) else {
            return Some(found);
        };
        top = above;
        all_full &= full(top);
        if !all_full && caret.y - top >= rows.max(1) {
            return Some(found);
        }
    }
    if top == found.field.top {
        return Some(found);
    }
    let last = found.field.top + found_rows(grid, found.field.top);
    let field = Field {
        top,
        ..found.field
    };
    read(grid, caret, field, last.max(caret.y))
}

/// Rows that the terminal itself joined to `y`.
fn found_rows(grid: &Grid, y: u16) -> u16 {
    (y..grid.rows.saturating_sub(1))
        .take_while(|&y| wrapped(grid, y))
        .fold(0, |rows, _| rows + 1)
}

/// Python's own prompt ends each row that goes on with a `\`.
fn slashed(grid: &Grid, caret: Caret, found: Found) -> Option<Found> {
    let right = grid.cols.checked_sub(1)?;
    let goes_on = |y: u16| {
        grid.slot(right, y)
            .is_some_and(|slot| slot.sym.as_str() == "\\")
    };
    let mut top = caret.y;
    while top > 0 && caret.y - top < MAX_ROWS && goes_on(top - 1) {
        top -= 1;
    }
    let mut last = caret.y;
    while last + 1 < grid.rows && goes_on(last) {
        last += 1;
    }
    let field = Field {
        top,
        right,
        wrap: Wrap::Slash,
        ..found.field
    };
    read(grid, caret, field, last)
}
