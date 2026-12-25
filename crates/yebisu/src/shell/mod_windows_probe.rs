//! What the tests of other modules read of the open windows.
use super::ModWindows;
use crate::mod_view::ModEvent;
use gpui::{App, FocusHandle};

impl ModWindows {
    pub(in crate::shell) fn drain_events(&mut self) -> Vec<ModEvent> {
        let open = self.open.iter_mut();
        open.flat_map(|open| open.state.events.drain()).collect()
    }

    pub(in crate::shell) fn focus_of(&mut self, overlay: &str, cx: &App) -> FocusHandle {
        let mut open = self.open.iter_mut();
        let open = open.find(|open| open.key.1 == overlay);
        let open = open.unwrap_or_else(|| panic!("{overlay} is not open"));
        open.state.focus_handle(cx)
    }

    pub(in crate::shell) fn close_all(&mut self) {
        let keys: Vec<_> = self.open.iter().map(|open| open.key.clone()).collect();
        for key in &keys {
            self.close(key);
        }
    }
}
