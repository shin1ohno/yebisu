//! A selection while a sheet, a field, Find or the palette covers the
//! terminal. The cover takes the input destination, and a selection belongs
//! to one; it comes back with the same destination, as the highlight that
//! does not pause typing.
use crate::{
    app::Smoke,
    handoff::{Selection, Stamp},
};

#[derive(Default)]
pub(crate) struct KeptSelection(Option<(Stamp, Selection)>);

impl Smoke {
    /// Remembers the selection a cover is about to end.
    pub(crate) fn keep_selection(&mut self) {
        let shown = self
            .copyable_selection()
            .filter(|selection| !selection.dragging)
            .cloned();
        if let (Some(stamp), Some(selection)) = (self.handoff.stamp.clone(), shown) {
            self.terminal.kept_selection.0 = Some((stamp, selection));
        }
    }

    /// A cover takes the input destination now.
    pub(crate) fn cover_selection(&mut self) {
        self.keep_selection();
        self.handoff.sync(None);
    }

    /// `Handoff::sync`, keeping the selection aside under a cover. The caller
    /// then checks its cells against the frame, as for any selection.
    pub(crate) fn sync_stamp(&mut self, stamp: Option<Stamp>) {
        if stamp.is_none() && self.terminal_covered() {
            self.keep_selection();
        }
        self.handoff.sync(stamp);
        if self.handoff.selection.is_none() && self.terminal.kept_selection.0.is_none() {
            self.terminal.shape = Default::default();
        }
        let Some(stamp) = &self.handoff.stamp else {
            return;
        };
        if let Some((kept, selection)) = self.terminal.kept_selection.0.take()
            && kept == *stamp
            && self.handoff.selection.is_none()
        {
            self.handoff.selection = Some(selection);
            self.handoff.passive_highlight = true;
        }
    }

    pub(super) fn terminal_covered(&self) -> bool {
        self.input_modal()
            || self.find.is_some()
            || self.find_handoff.paused
            || self.native_field_open()
    }
}

#[cfg(test)]
#[path = "kept_selection_tests.rs"]
mod tests;
