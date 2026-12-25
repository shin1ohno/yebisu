//! QR codes drawn with characters: a login that no text rule can read, and any
//! camera can. They are found by their three corner squares.

use super::{page::Page, scan::Shade};
use unicode_width::UnicodeWidthChar;

/// Half cells: dark, bright, or part of a text.
const DARK: u8 = 0;
const BRIGHT: u8 = 1;
const TEXT: u8 = 2;

/// Modules on each side of a corner square.
const SQUARE: usize = 7;
/// Rows and columns that are looked at; a code has at most 177 modules.
const MAX_COLUMNS: usize = 400;

/// The cells of one row of a code: their columns, and where they are in the
/// text of the page.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CodeRow {
    pub cells: Vec<(usize, usize)>,
}

struct Picture {
    columns: usize,
    /// Two half rows for each row.
    halves: Vec<Vec<u8>>,
    /// Column and text position of each character, by row.
    cells: Vec<Vec<(usize, usize)>>,
}

impl Picture {
    fn new(page: &Page, shade: &impl Fn(usize) -> Shade) -> Self {
        let mut picture = Self {
            columns: 0,
            halves: Vec::with_capacity(page.rows.len() * 2),
            cells: Vec::with_capacity(page.rows.len()),
        };
        for row in &page.rows {
            let (mut upper, mut lower, mut cells) = (Vec::new(), Vec::new(), Vec::new());
            for (at, character) in page.text[row.range()].char_indices() {
                let width = character.width().unwrap_or(0);
                if upper.len() + width > MAX_COLUMNS {
                    break;
                }
                let at = row.start + at;
                cells.push((upper.len(), at));
                let (top, bottom) = halves(character, || shade(at));
                for _ in 0..width {
                    upper.push(top);
                    lower.push(bottom);
                }
            }
            picture.columns = picture.columns.max(upper.len());
            picture.halves.extend([upper, lower]);
            picture.cells.push(cells);
        }
        picture
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        self.halves
            .get(y)
            .and_then(|row| row.get(x))
            .copied()
            .unwrap_or(DARK)
    }

    /// Whether a corner square begins at a half cell; a module is `scale` half
    /// cells high and as many columns wide.
    fn square(&self, x: usize, y: usize, scale: usize) -> bool {
        let edge = self.at(x, y);
        // The first cell inside the edge tells most areas apart that are even.
        if edge == TEXT || self.at(x + scale, y + scale) != 1 - edge {
            return false;
        }
        (0..SQUARE).all(|row| {
            (0..SQUARE).all(|column| {
                let ring = row
                    .min(column)
                    .min(SQUARE - 1 - row)
                    .min(SQUARE - 1 - column);
                let wanted = if ring == 1 { 1 - edge } else { edge };
                let (x, y) = (x + column * scale, y + row * scale);
                self.at(x, y) == wanted && self.at(x + scale - 1, y + scale - 1) == wanted
            })
        })
    }

    /// The columns of `row` around `x` that are no text.
    fn extent(&self, row: usize, x: usize) -> Option<std::ops::Range<usize>> {
        let graphic = |x: usize| self.at(x, row * 2) != TEXT;
        if !graphic(x) {
            return None;
        }
        let from = (0..x).rev().take_while(|x| graphic(*x)).last().unwrap_or(x);
        let to = (x..self.columns).take_while(|x| graphic(*x)).last()? + 1;
        let changes = (from + 1..to)
            .filter(|x| {
                self.at(*x, row * 2) != self.at(x - 1, row * 2)
                    || self.at(*x, row * 2 + 1) != self.at(x - 1, row * 2 + 1)
            })
            .count();
        (changes >= 2 && to - from >= 2 * SQUARE).then_some(from..to)
    }
}

/// What the two halves of a cell show.
fn halves(character: char, shade: impl FnOnce() -> Shade) -> (u8, u8) {
    let bit = |bright: bool| if bright { BRIGHT } else { DARK };
    let shown = match character {
        ' ' => (false, false),
        '█' => (true, true),
        '▀' => (true, false),
        '▄' => (false, true),
        '#' | '@' => (true, true), // drawn without block characters
        _ => return (TEXT, TEXT),
    };
    let Shade { ink, paper } = shade();
    let half = |inked: bool| bit(if inked { ink } else { paper });
    (half(shown.0), half(shown.1))
}

/// The rows of every QR code on `page`. `shade` is the brightness of the
/// character at a position of the text.
pub(super) fn find(page: &Page, shade: impl Fn(usize) -> Shade) -> Vec<CodeRow> {
    let picture = Picture::new(page, &shade);
    let mut hidden = vec![None; page.rows.len()];
    for scale in [1, 2] {
        let height = SQUARE * scale;
        for y in 0..(picture.halves.len() + 1).saturating_sub(height) {
            for x in 0..(picture.columns + 1).saturating_sub(height) {
                if !picture.square(x, y, scale) {
                    continue;
                }
                let (first, last) = (y / 2, (y + height - 1) / 2);
                let down =
                    (first..page.rows.len()).map_while(|row| Some((row, picture.extent(row, x)?)));
                let up = (0..first)
                    .rev()
                    .map_while(|row| Some((row, picture.extent(row, x)?)));
                let rows: Vec<_> = down.chain(up).collect();
                if rows.iter().any(|(row, _)| *row == last) {
                    for (row, extent) in rows {
                        hidden[row] = Some(extent);
                    }
                }
            }
        }
    }
    hidden
        .into_iter()
        .zip(&picture.cells)
        .filter_map(|(extent, cells)| {
            let extent = extent?;
            let cells = cells
                .iter()
                .filter(|(column, _)| extent.contains(column))
                .copied()
                .collect();
            Some(CodeRow { cells })
        })
        .collect()
}

#[cfg(test)]
#[path = "qr_tests.rs"]
mod tests;
