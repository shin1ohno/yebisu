//! The confirmed frame with the guess patched in: one frame for the painted
//! caret, the marked text and the IME's rectangles.
use super::screen::Region;
use sheprd_client::protocol::{CellData, FrameData, PaneSurfaceFrame};
use std::sync::Arc;
use yebisu_predict::{Overlay, OverlayCell, Style};

/// The last composed frame, reused until its base or the guess changes.
pub(super) struct Composed {
    base: Arc<PaneSurfaceFrame>,
    surface: Arc<PaneSurfaceFrame>,
    /// Cells of `surface` that differ from `base`.
    touched: Vec<usize>,
    pub(super) stale: bool,
}

/// What the composed frame shows, and where.
#[derive(Clone, Copy)]
pub(super) struct Guess<'a> {
    pub(super) region: &'a Region,
    pub(super) overlay: &'a Overlay,
    /// The confirmed frame has its cursor on the caret.
    pub(super) parked: bool,
}

/// `base` with the guess in it. A key typed on an unchanged frame rewrites
/// the few cells that differ instead of copying every cell.
pub(super) fn compose(
    cache: &mut Option<Composed>,
    base: &Arc<PaneSurfaceFrame>,
    guess: Guess<'_>,
) -> Arc<PaneSurfaceFrame> {
    if let Some(composed) = cache
        && Arc::ptr_eq(&composed.base, base)
    {
        if !composed.stale {
            return composed.surface.clone();
        }
        if let Some(surface) = Arc::get_mut(&mut composed.surface) {
            restore(surface, base, guess.region, &composed.touched);
            composed.touched = patch(surface, base, guess);
            composed.stale = false;
            return composed.surface.clone();
        }
    }
    let mut surface = PaneSurfaceFrame::clone(base);
    let touched = patch(&mut surface, base, guess);
    let surface = Arc::new(surface);
    *cache = Some(Composed {
        base: base.clone(),
        surface: surface.clone(),
        touched,
        stale: false,
    });
    surface
}

fn restore(
    surface: &mut PaneSurfaceFrame,
    base: &PaneSurfaceFrame,
    region: &Region,
    touched: &[usize],
) {
    let (Some(frame), Some(base)) = (region.frame_mut(surface), region.frame(base)) else {
        return;
    };
    for &at in touched {
        if let (Some(cell), Some(old)) = (frame.cells.get_mut(at), base.cells.get(at)) {
            cell.clone_from(old);
        }
    }
    frame.cursor.clone_from(&base.cursor);
}

fn patch(surface: &mut PaneSurfaceFrame, base: &PaneSurfaceFrame, guess: Guess<'_>) -> Vec<usize> {
    let Guess {
        region, overlay, ..
    } = guess;
    let mut touched = Vec::new();
    let (Some(frame), Some(base)) = (region.frame_mut(surface), region.frame(base)) else {
        return touched;
    };
    for cell in &overlay.cells {
        put(frame, base, guess, cell, &mut touched);
    }
    // Most programs that hide the cursor keep it where they draw their own
    // caret; it stays hidden and moves along, because the IME is placed by it.
    // One that parks it elsewhere keeps the IME there: moving it for a guess
    // and back for each answer would make the candidates jump.
    if let (Some(cursor), Some((x, y))) = (
        frame.cursor.as_mut().filter(|_| guess.parked),
        overlay.caret.and_then(|(x, y)| region.global(x, y)),
    ) {
        (cursor.x, cursor.y) = (x, y);
    }
    touched
}

/// Writes one guessed character over one or two columns, inside `region`.
fn put(
    frame: &mut FrameData,
    base: &FrameData,
    guess: Guess<'_>,
    cell: &OverlayCell,
    touched: &mut Vec<usize>,
) {
    let region = guess.region;
    let wide = cell.width > 1;
    let (Some((x, y)), true) = (
        region.global(cell.x, cell.y),
        !wide || region.global(cell.x + 1, cell.y).is_some(),
    ) else {
        return;
    };
    let at = usize::from(y) * usize::from(frame.width) + usize::from(x);
    let last = at + usize::from(wide);
    if last >= frame.cells.len() {
        return;
    }
    // Half of a wide character never stays behind.
    if frame.cells.get(at).is_some_and(|cell| cell.skip) && cell.x > 0 {
        blank(frame, at - 1, touched);
    }
    if region
        .global(cell.x + u16::from(cell.width), cell.y)
        .is_some()
        && frame.cells.get(last + 1).is_some_and(|cell| cell.skip)
    {
        blank(frame, last + 1, touched);
    }
    let style = look(base, cell, at);
    let glyph = CellData {
        symbol: cell.symbol.clone(),
        fg: style.fg,
        bg: style.bg,
        modifier: style.modifier,
        skip: false,
        hyperlink: None,
    };
    if wide && let Some(spacer) = frame.cells.get_mut(last) {
        *spacer = CellData {
            symbol: String::new(),
            skip: true,
            ..glyph.clone()
        };
        touched.push(last);
    }
    if let Some(cell) = frame.cells.get_mut(at) {
        *cell = glyph;
        touched.push(at);
    }
}

/// The look the engine asked for. A character typed on an empty line has none
/// to copy yet: it stands on the ground of the cell it covers. Under a caret
/// Herdr 1 sends as exchanged colours, that is the ground beside it.
fn look(base: &FrameData, cell: &OverlayCell, at: usize) -> Style {
    let mut style = cell.style;
    if style.bg == 0 {
        let hidden = base.cursor.as_ref().filter(|cursor| !cursor.visible);
        let caret = hidden
            .map(|cursor| usize::from(cursor.y) * usize::from(base.width) + usize::from(cursor.x));
        let ground = |at: usize| base.cells.get(at).map(|cell| (cell.bg, cell.modifier));
        style.bg = match ground(at) {
            Some((_, modifier))
                if caret == Some(at) && cell.x > 0 && modifier & Style::REVERSED == 0 =>
            {
                ground(at - 1).map_or(0, |beside| beside.0)
            }
            covered => covered.map_or(0, |covered| covered.0),
        };
    }
    style
}

fn blank(frame: &mut FrameData, at: usize, touched: &mut Vec<usize>) {
    if let Some(cell) = frame.cells.get_mut(at) {
        " ".clone_into(&mut cell.symbol);
        cell.skip = false;
        touched.push(at);
    }
}

#[cfg(test)]
#[path = "compose_tests.rs"]
mod tests;
