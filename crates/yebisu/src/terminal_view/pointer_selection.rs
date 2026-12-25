//! What a pointer press on the terminal means for the selection beyond a new
//! one (handoff_view.rs): Shift extends the selection there is, and the cell
//! a plain tap leaves highlighted is no selection to copy.
use super::selection_shape::Shape;
use crate::{app::Smoke, handoff::Selection};
use gpui::{Context, MouseDownEvent, Window};

/// The cell the last pointer press or tap landed on, while that press was
/// a tap by its start: no Select, one click.
#[derive(Default)]
pub(crate) struct TapCell(Option<(u16, u16)>);

impl Smoke {
    pub(super) fn pointer_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count < 2 {
            self.handoff.second_press.forget();
        }
        if self.extend_selection(event, window, cx) {
            // A block grows as a block, a word or line cell by cell.
            if !matches!(self.terminal.shape, Shape::Block(_)) {
                self.terminal.shape = Shape::Cells;
            }
        } else {
            self.selection_down(event, window, cx);
            self.shape_selection(event);
        }
        self.caret_press(event);
        self.note_second_press(event);
        let selection = self.handoff.selection.as_ref();
        self.terminal.tap_cell = TapCell(
            selection
                .filter(|_| self.handoff.tap_to_type)
                .map(|selection| selection.anchor),
        );
    }

    /// Whether the highlight is only the cell a tap landed on: it shows where
    /// the tap was, and copying it would replace the clipboard with one
    /// character nobody selected.
    fn tap_left_highlight(&self) -> bool {
        self.handoff.passive_highlight
            && self
                .handoff
                .selection
                .as_ref()
                .is_some_and(|s| s.anchor == s.end && self.terminal.tap_cell.0 == Some(s.anchor))
    }

    /// The selection Copy reads: none while only a tap's cell is highlighted.
    pub(crate) fn copyable_selection(&self) -> Option<&Selection> {
        self.handoff
            .selection
            .as_ref()
            .filter(|_| !self.tap_left_highlight())
    }

    /// Shift + press with a selection shown: its end moves to the pressed cell
    /// and follows the pointer until the release, its anchor stays. Returns
    /// false, with nothing changed, when there is nothing to extend: the press
    /// is then an ordinary one, as it is in another pane than the anchor's.
    fn extend_selection(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !event.modifiers.shift
            || self.handoff.touch_owner.is_some()
            || !self.terminal.geometry.contains(event.position)
        {
            return false;
        }
        self.sync_handoff();
        if self.handoff.stamp.is_none() || self.tap_left_highlight() {
            return false;
        }
        let geometry = &self.terminal.geometry;
        let (Some(selection), Some(surface)) =
            (&self.handoff.selection, &self.terminal.live.surface)
        else {
            return false;
        };
        let Some(end) = geometry.cell_at(surface, event.position, None) else {
            return false;
        };
        if geometry.cell_at(surface, event.position, Some(selection.anchor)) != Some(end) {
            return false;
        }
        self.input_transition(|this| {
            this.terminal_focus.focus(window, cx);
            this.handoff.cancel();
            this.handoff.passive_highlight = false;
            this.handoff.tap_to_type = false;
            this.terminal.input.detach();
            let stretched = this.stretch_to(end);
            if let Some(selection) = &mut this.handoff.selection {
                if !stretched {
                    selection.end = end;
                }
                selection.dragging = true;
            }
        });
        cx.notify();
        true
    }
}

#[cfg(test)]
#[path = "pointer_selection_tests.rs"]
mod tests;
