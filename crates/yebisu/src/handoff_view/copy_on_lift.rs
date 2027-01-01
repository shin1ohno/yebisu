//! Copy: On selection, and what stays afterwards (settings/after_copy.rs).
use crate::app::Smoke;
use gpui::{Context, Window};

impl Smoke {
    /// The selection just ended with Copy: On selection. It is copied, and
    /// with After copying: Clear it then goes as the edit bar's Cancel ends
    /// it, so the next key types. A text too long to copy stays selected.
    pub(crate) fn copy_on_lift(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.copy_finished_selection(cx) {
            return;
        }
        if self.handoff.passive_highlight {
            // A plain tap's one cell: typing goes on already.
            self.handoff.passive_highlight = false;
            self.handoff.selection = None;
            cx.notify();
        } else {
            self.cancel_selection(window, cx);
        }
    }

    /// The same for a selection that was made after its press had ended
    /// (`terminal_view/second_press.rs`); the terminal has the keys already.
    pub(crate) fn copy_late_selection(&mut self, cx: &mut Context<Self>) {
        if self.copy_finished_selection(cx) {
            self.input_transition(|this| this.end_selection());
        }
    }

    /// Copies the selection. Whether it goes now.
    fn copy_finished_selection(&mut self, cx: &mut Context<Self>) -> bool {
        self.copy_selection(cx);
        // As `copy_selection` reads it: a block is not the text between its ends.
        // A plain tap's one cell is not copied, and goes all the same.
        self.handoff.clear_after_copy
            && (self.handoff.passive_highlight || self.selected_text(false).is_some())
    }
}
