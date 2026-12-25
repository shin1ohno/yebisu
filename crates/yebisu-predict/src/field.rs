//! Where an input line sits on the screen, and how its text fills the rows.

use crate::{
    Style,
    boxed::Shape,
    boxfind::{self, Sight},
    grid::{Caret, Grid},
    line::{Glyph, Line},
};

/// Set by the emulator on the last cell of a row that continues on the next.
const SOFT_WRAP: u16 = 1 << 9;
/// Blanks that separate a line from text the program put at the right edge.
const GAP: u16 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wrap {
    /// How this program continues a full row is not known: text that would
    /// leave the row has no predicted place.
    Unknown,
    /// The next row starts at the field's `cont` column, mid-word if need be.
    Char,
    /// The same, but the caret stays behind a full row until more is typed:
    /// the terminal's own wrap, without a line editor.
    Late,
    /// As `Late`, and a `\\` stands behind each row that goes on: Python's
    /// own prompt.
    Slash,
    /// An agent's input box, which has its own rules.
    Box(Shape),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    /// The row of the first glyph.
    pub(crate) top: u16,
    pub(crate) left: u16,
    /// The first column of the rows after `top`.
    pub(crate) cont: u16,
    /// One past the last usable column.
    pub(crate) right: u16,
    pub(crate) wrap: Wrap,
}

/// A line's text placed on rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Laid {
    /// Column and row of each glyph, in order.
    pub(crate) places: Vec<(u16, u16)>,
    pub(crate) caret: (u16, u16),
    /// Where the next glyph would go.
    pub(crate) end: (u16, u16),
}

impl Field {
    /// Places `line`; `None` when a glyph has no known place. Rows from
    /// `rows` on are below the screen, which will have scrolled.
    pub(crate) fn lay(&self, line: &Line, rows: u16) -> Option<Laid> {
        if let Wrap::Box(shape) = self.wrap {
            return shape.lay(line, rows);
        }
        let (mut x, mut y) = (self.left, self.top);
        let late = matches!(self.wrap, Wrap::Late | Wrap::Slash);
        let mut places = Vec::with_capacity(line.glyphs.len());
        let mut caret = None;
        for (index, glyph) in line.glyphs.iter().enumerate() {
            if index == line.caret && late {
                caret = Some((x, y));
            }
            if x + u16::from(glyph.width) > self.right {
                self.next_row(&mut x, &mut y)?;
            }
            if index == line.caret && !late {
                caret = Some((x, y));
            }
            places.push((x, y));
            x += u16::from(glyph.width);
        }
        if x >= self.right && !late {
            self.next_row(&mut x, &mut y)?;
        }
        if y >= rows && y - (rows - 1) > self.top {
            // The line's own first row would leave the screen.
            return None;
        }
        let mut caret = caret.unwrap_or((x, y));
        if self.wrap == Wrap::Late {
            // The terminal's cursor has no place behind the last column.
            caret.0 = caret.0.min(self.right.saturating_sub(1));
        }
        Some(Laid {
            places,
            caret,
            end: (x, y),
        })
    }

    /// What stands behind the rows of `laid` that go on.
    pub(crate) fn marks(&self, laid: &Laid, line: &Line) -> Vec<(u16, u16)> {
        if self.wrap != Wrap::Slash {
            return Vec::new();
        }
        let steps = laid.places.iter().zip(laid.places.iter().skip(1));
        steps
            .zip(&line.glyphs)
            .filter(|((here, next), _)| here.1 != next.1)
            .map(|((here, _), glyph)| (here.0 + u16::from(glyph.width), here.1))
            .collect()
    }

    fn next_row(&self, x: &mut u16, y: &mut u16) -> Option<()> {
        if self.wrap == Wrap::Unknown {
            return None;
        }
        (*x, *y) = (self.cont, *y + 1);
        Some(())
    }
}

/// An input line read from the screen: its field, its text up to the last
/// typed character, and the suggestion drawn after it.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub(crate) field: Field,
    pub(crate) line: Line,
    pub(crate) ghost: Vec<Glyph>,
}

/// Grey enough to be a suggestion or a placeholder rather than typed text.
pub(crate) fn faint(style: Style) -> bool {
    const INDEXED: u32 = 1 << 24;
    const RGB: u32 = 2 << 24;
    if style.dim() {
        return true;
    }
    match style.fg >> 24 {
        0 => style.fg == 9,
        1 => {
            let index = style.fg - INDEXED;
            index == 8 || (236..=248).contains(&index)
        }
        2 => {
            let value = style.fg - RGB;
            let (r, g, b) = (value >> 16 & 255, value >> 8 & 255, value & 255);
            let (low, high) = (r.min(g).min(b), r.max(g).max(b));
            high - low < 24 && (60..=170).contains(&high)
        }
        _ => false,
    }
}

/// Reads the caret's line. The text starts at the screen's edge, prompt
/// included: what of it is editable is the tracker's knowledge (`floor`).
pub(crate) fn find(grid: &Grid, caret: Caret) -> Option<Found> {
    match boxfind::find(grid, caret) {
        Sight::Open(found) => return Some(found),
        Sight::Closed => return None,
        Sight::None => {}
    }
    let mut top = caret.y;
    while top > 0 && wrapped(grid, top - 1) {
        top -= 1;
    }
    let mut last = caret.y;
    while last + 1 < grid.rows && wrapped(grid, last) {
        last += 1;
    }
    let right = border(grid, caret)
        .or_else(|| shade(grid, caret))
        .or_else(|| fenced(grid, caret))
        .unwrap_or(grid.cols);
    let field = Field {
        top,
        left: 0,
        cont: 0,
        right,
        wrap: if right == grid.cols {
            Wrap::Char
        } else {
            Wrap::Unknown
        },
    };
    read(grid, caret, field, last)
}

/// The terminal itself went on from row `y` to the next.
pub(crate) fn wrapped(grid: &Grid, y: u16) -> bool {
    grid.cols
        .checked_sub(1)
        .and_then(|x| grid.slot(x, y))
        .is_some_and(|slot| slot.style.modifier & SOFT_WRAP != 0)
}

/// Reads the text of `field` down to row `last`.
pub(crate) fn read(grid: &Grid, caret: Caret, field: Field, last: u16) -> Option<Found> {
    let (top, right) = (field.top, field.right);
    let (end, ghost_end) = extent(grid, caret, last, right);
    let mut line = Line::default();
    let mut ghost = Vec::new();
    let mut at_caret = None;
    for y in top..=last {
        for x in 0..right {
            let here = (y, x);
            // Behind a full row the caret stands before the next one's text.
            if here >= (caret.y, caret.x) && at_caret.is_none() {
                at_caret = Some(line.glyphs.len());
            }
            if here >= ghost_end.max(end) && here >= (caret.y, caret.x) {
                break;
            }
            let slot = grid.slot(x, y)?;
            if slot.spacer {
                continue;
            }
            let mut style = slot.style;
            if here == (caret.y, caret.x) {
                style = crate::draw::under_caret(grid, style);
            }
            let text = slot.sym.as_str();
            let mut glyph = Glyph::new(if text.is_empty() { " " } else { text }, style, false);
            glyph.width = if grid.slot(x + 1, y).is_some_and(|next| next.spacer) {
                2
            } else {
                1
            };
            if here < end.max((caret.y, caret.x)) {
                line.glyphs.push(glyph);
            } else {
                ghost.push(glyph);
            }
        }
    }
    line.caret = at_caret.unwrap_or(line.glyphs.len());
    line.floor = line.caret;
    Some(Found { field, line, ghost })
}

/// Columns a box keeps free at the right end of its shaded area.
const PAD: u16 = 2;

/// Where text has to end in a box that shows its right edge only by shading:
/// a run of one background from the text on that stops before the screen
/// does.
fn shade(grid: &Grid, caret: Caret) -> Option<u16> {
    let ground = |x: u16| grid.slot(x, caret.y).map(|slot| slot.style.bg);
    let own = ground(caret.x.checked_sub(1)?)?;
    let end = (caret.x + 1..grid.cols).find(|&x| ground(x) != Some(own))?;
    (own != 0).then(|| end.saturating_sub(PAD))
}

/// The same for a box over the whole width that shows only its upper and
/// lower edge.
fn fenced(grid: &Grid, caret: Caret) -> Option<u16> {
    const ROWS: u16 = 12;
    let edge = |y: u16| {
        let text = grid.row_text(y);
        let line = |c: &char| matches!(c, '▀' | '▄' | '─' | '━' | '▁' | '▔');
        text.chars().filter(line).count() * 5 >= usize::from(grid.cols) * 4
    };
    let above = (caret.y.saturating_sub(ROWS)..caret.y).any(edge);
    let below = (caret.y + 1..grid.rows.min(caret.y + ROWS)).any(edge);
    (above && below).then(|| grid.cols.saturating_sub(2 * PAD))
}

/// The column of a box's right edge on the caret's row.
fn border(grid: &Grid, caret: Caret) -> Option<u16> {
    (caret.x + 1..grid.cols).rev().find_map(|x| {
        let slot = grid.slot(x, caret.y)?;
        if slot.sym.blank() {
            return None;
        }
        Some(matches!(slot.sym.as_str(), "│" | "┃" | "║" | "▏" | "▕").then_some(x))
    })?
}

/// Where typed text ends and where the suggestion after it ends, both as
/// (row, column), exclusive. Text flush with the right edge behind a gap is
/// the program's own (a right prompt).
fn extent(grid: &Grid, caret: Caret, last: u16, right: u16) -> ((u16, u16), (u16, u16)) {
    let mut end = (caret.y, caret.x);
    let mut ghost_end = end;
    let mut gap = 0;
    let mut before_gap = None;
    for y in caret.y..=last {
        let from = if y == caret.y { caret.x } else { 0 };
        for x in from..right {
            let Some(slot) = grid.slot(x, y) else {
                continue;
            };
            if slot.spacer {
                continue;
            }
            if slot.sym.blank() {
                gap += 1;
                continue;
            }
            if gap >= GAP {
                before_gap = Some((end, ghost_end));
            }
            gap = 0;
            let next = (
                y,
                x + if grid.slot(x + 1, y).is_some_and(|next| next.spacer) {
                    2
                } else {
                    1
                },
            );
            if faint(slot.style) && ghost_end >= end {
                ghost_end = next;
            } else {
                end = next;
                ghost_end = next;
            }
        }
    }
    let flush = end.max(ghost_end).1 + 2 > right;
    match before_gap {
        Some(before) if flush && last == caret.y => before,
        _ => (end, ghost_end),
    }
}
