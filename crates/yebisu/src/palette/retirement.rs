//! Palette native-client handoff.
use crate::app::Smoke;

impl Smoke {
    pub(crate) fn local_palette_retirement(&self) -> Option<u64> {
        use std::sync::atomic::Ordering;
        let session = self.actions.palette.session.as_ref()?;
        let retiring = self.actions.palette.retiring.as_ref()?;
        (retiring.retirement_prepared
            && retiring.owner.admits_reopen(&session.owner)
            && session.owner == self.palette_owner()
            && !session.native_ready.load(Ordering::Acquire))
        .then_some(session.identity)
    }

    pub(crate) fn inherits_retired_palette(&self, frame: u64, window: &gpui::Window) -> bool {
        let Some(retiring) = self.actions.palette.retiring.as_ref() else {
            return false;
        };
        !self.actions.palette.is_open()
            && retiring.retirement_prepared
            && retiring.retirement_frame == Some(frame)
            && self.actions.palette.frames == frame
            && retiring.owner == self.palette_owner()
            && self.retirement.reason.is_none()
            && !self.terminal.input.requires_gesture()
            && self.terminal_focus.is_focused(window)
            && window.is_window_active()
            && !self.input_modal()
            && self.find.is_none()
            && !self.native_field_open()
    }
}
