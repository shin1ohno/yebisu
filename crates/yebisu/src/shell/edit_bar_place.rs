//! L5: where the edit bar goes when it is a selection's one edit menu
//! (SH1-758). A touch and hold, then drag (`handoff_view/hold_selection.rs`)
//! used to end with the iPadOS edit menu at the lift beside the bar at the
//! terminal's top. The lift now shows only the bar, placed as iPadOS places
//! its edit menu: centred over the range, above it when there is room in the
//! terminal, else below it, kept inside the terminal. While the finger drags
//! the range it is hidden, as iPadOS hides its menu during a drag. A long
//! press or a secondary click on an existing selection moves the bar there
//! too, and shows no iPadOS menu (`edit_menu_gestures.rs`). Other
//! selections keep the bar at the terminal's top until then.
use super::{EDIT_BAR_HEIGHT, EditBarItem};
use crate::{
    app::Smoke,
    handoff::Hold,
    hosts::mutants::{Mutant, mutated},
    shell::style::metric,
};
use gpui::{Bounds, Pixels, Point, point, px};

/// The room iPadOS leaves between a selection and its menu for the arrow.
pub(crate) const SELECTION_GAP: f32 = metric::INLINE_GAP;
/// The bar's distance from the terminal's edges.
pub(crate) const CANVAS_MARGIN: f32 = metric::SMALL_INSET;

/// The touch range the bar is the edit menu of: its anchor and end cells.
pub(super) type HeldRange = ((u16, u16), (u16, u16));

/// Where the bar's top-left corner goes, in window coordinates, for a
/// selection drawn over `target` in a terminal drawn over `canvas`: centred
/// over the selection, above it when it fits there, else below it, else at
/// the top of the terminal over the selection; then kept inside `canvas`.
pub(crate) fn bar_origin(
    target: Bounds<Pixels>,
    canvas: Bounds<Pixels>,
    (width, height): (f32, f32),
) -> (f32, f32) {
    let left = f32::from(canvas.left()) + CANVAS_MARGIN;
    let top = f32::from(canvas.top()) + CANVAS_MARGIN;
    let right = f32::from(canvas.right()) - CANVAS_MARGIN - width;
    let bottom = f32::from(canvas.bottom()) - CANVAS_MARGIN - height;
    let above = f32::from(target.top()) - SELECTION_GAP - height;
    let below = f32::from(target.bottom()) + SELECTION_GAP;
    let y = if above >= top {
        above
    } else if below <= bottom {
        below
    } else {
        top
    };
    let x = f32::from(target.center().x) - width / 2.;
    (x.min(right).max(left), y)
}

#[cfg(test)]
pub(crate) fn bar_size(items: &[EditBarItem], canvas_width: f32) -> (f32, f32) {
    size_with(items, canvas_width, EditBarItem::width)
}

/// The bar's size with `items`: the buttons' widths and the rules between
/// them, no wider than the terminal leaves.
fn size_with(
    items: &[EditBarItem],
    canvas_width: f32,
    width_of: impl Fn(EditBarItem) -> f32,
) -> (f32, f32) {
    let width = items.iter().map(|item| width_of(*item)).sum::<f32>()
        + metric::LINE * items.len().saturating_sub(1) as f32;
    (
        width.min(canvas_width - CANVAS_MARGIN * 2.).max(0.),
        EDIT_BAR_HEIGHT,
    )
}

impl Smoke {
    /// A touch and hold, then drag, ended its range, or a long press or a
    /// secondary click asked for the current selection's menu: the bar is
    /// now that selection's edit menu, placed next to it.
    pub(crate) fn place_edit_bar_at_selection(&mut self) {
        self.shell.edit_bar.held = self
            .handoff
            .selection
            .as_ref()
            .map(|selection| (selection.anchor, selection.end));
    }

    /// The finger still drags a touch range out: no menu until the lift.
    pub(super) fn edit_bar_hidden_for_drag(&self) -> bool {
        self.handoff.hold == Some(Hold::Selecting) && !mutated(Mutant::EditBarAtTop)
    }

    /// Where the bar's top-left corner goes for the current selection, in
    /// window coordinates, or `None` to keep it at the terminal's top: the
    /// selection is not the touch range the bar was placed for, or the
    /// terminal does not draw it now.
    pub(super) fn edit_bar_origin(&self, items: &[EditBarItem]) -> Option<Point<Pixels>> {
        let selection = self
            .handoff
            .selection
            .as_ref()
            .filter(|selection| !selection.dragging)?;
        if self.shell.edit_bar.held != Some((selection.anchor, selection.end))
            || mutated(Mutant::EditBarAtTop)
        {
            return None;
        }
        let surface = self.terminal.live.surface.as_ref()?;
        let canvas = self.terminal.canvas_bounds?;
        let geometry = &self.terminal.geometry;
        let target = geometry
            .cell_bounds(surface, selection.anchor)?
            .union(&geometry.cell_bounds(surface, selection.end)?);
        let bar = &self.shell.edit_bar;
        let size = size_with(items, f32::from(canvas.size.width), |item| {
            bar.width_of(item)
        });
        let (x, y) = bar_origin(target, canvas, size);
        Some(point(px(x), px(y)))
    }
}
