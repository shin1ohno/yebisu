//! The guess for a line that grows past the bottom of the screen: every row
//! moves up.

use crate::{Overlay, OverlayCell, Style, apply::State, engine::Lock, field::Laid, grid::Grid};

/// The whole screen as it will be, where it differs from the one confirmed.
/// Only a line with the terminal's own cursor is drawn so.
pub(crate) fn overlay(grid: &Grid, lock: &Lock, state: &State, laid: &Laid) -> Option<Overlay> {
    if matches!(lock.caret.kind, crate::grid::CaretKind::Drawn(_)) {
        return None;
    }
    let last = laid.end.1.max(laid.caret.1);
    let up = last - (grid.rows - 1);
    let mut cells = Vec::new();
    let mut put = |x: u16, y: u16, symbol: &str, style: Style, width: u8, unconfirmed: bool| {
        let same = grid.slot(x, y).is_some_and(|slot| {
            let blank = slot.sym.blank() && symbol.trim().is_empty();
            !slot.spacer && slot.style == style && (blank || slot.sym.as_str() == symbol)
        });
        if !same || unconfirmed {
            cells.push(OverlayCell {
                x,
                y,
                symbol: if symbol.is_empty() { " " } else { symbol }.to_owned(),
                style,
                width,
                unconfirmed,
            });
        }
    };
    let first = lock.field.top.checked_sub(up)?;
    for y in 0..first {
        for x in 0..grid.cols {
            let Some(slot) = grid.slot(x, y + up).filter(|slot| !slot.spacer) else {
                continue;
            };
            let wide = grid.slot(x + 1, y + up).is_some_and(|next| next.spacer);
            let width = if wide { 2 } else { 1 };
            put(x, y, slot.sym.as_str(), slot.style, width, false);
        }
    }
    let mut filled = vec![false; usize::from(grid.cols) * usize::from(grid.rows)];
    let index = |x: u16, y: u16| usize::from(y) * usize::from(grid.cols) + usize::from(x);
    for (glyph, &(x, y)) in state.line.glyphs.iter().zip(&laid.places) {
        let y = y.checked_sub(up)?;
        put(
            x,
            y,
            glyph.sym.as_str(),
            glyph.style,
            glyph.width,
            glyph.guess,
        );
        for x in x..x + u16::from(glyph.width) {
            if let Some(cell) = filled.get_mut(index(x, y)) {
                *cell = true;
            }
        }
    }
    for (x, y) in lock.field.marks(laid, &state.line) {
        let y = y.checked_sub(up)?;
        put(x, y, "\\", Style::default(), 1, false);
        if let Some(cell) = filled.get_mut(index(x, y)) {
            *cell = true;
        }
    }
    for y in first..grid.rows {
        for x in 0..grid.cols {
            if !filled.get(index(x, y)).copied().unwrap_or(true) {
                put(x, y, " ", Style::default(), 1, false);
            }
        }
    }
    Some(Overlay {
        cells,
        caret: Some((laid.caret.0, laid.caret.1.checked_sub(up)?)),
    })
}
