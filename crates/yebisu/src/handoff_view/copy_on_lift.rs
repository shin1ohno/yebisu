//! Copy: On selection, and what stays afterwards (settings/after_copy.rs).
use crate::app::Smoke;
use gpui::{Context, Window};

impl Smoke {
    /// The selection just ended with Copy: On selection. It is copied, and
    /// with After copying: Clear it then goes as the edit bar's Cancel ends
    /// it, so the next key types. A text too long to copy stays selected.
    pub(crate) fn copy_on_lift(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
        if !self.handoff.clear_after_copy {
            return;
        }
        // As `copy_selection` reads it: a block is not the text between its ends.
        let copied = (self.handoff.selection.as_ref())
            .is_some_and(|selection| self.selection_text(selection, false).is_some());
        if !copied {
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
}
