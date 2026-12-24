//! The hardware keys that find a terminal: ⌘P opens search, as the official
//! app's Go to, and ⇧⌘M the pane map.
use crate::app::Smoke;
use gpui::{Context, KeyDownEvent, Keystroke, Window};

const SEARCH: &str = "cmd-p";
const PANE_MAP: &str = "cmd-shift-m";

/// Whether `event` is the key `shortcut` names.
pub(in crate::shell) fn is(event: &KeyDownEvent, shortcut: &'static str) -> bool {
    Keystroke::parse(shortcut).is_ok_and(|binding| {
        binding.key == event.keystroke.key && binding.modifiers == event.keystroke.modifiers
    })
}

impl Smoke {
    /// Whether the app's own ⌘ keys work now: not under a sheet or Find, not
    /// during a composition, and not while ⌘ belongs to the terminal.
    pub(in crate::shell) fn app_keys_free(&self, window: &Window) -> bool {
        crate::actions::catalog_context_available(&self.terminal)
            && !crate::actions::command_priority_masked(&self.terminal, &self.actions)
            && !self.input_modal()
            && !self.search_open()
            && self.find.is_none()
            && window.is_window_active()
    }

    /// Runs the key when it is one of search's. The terminal never gets it
    /// then, nor its repeats and its release.
    pub(crate) fn search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let map = is(event, PANE_MAP);
        if !(map || is(event, SEARCH)) || !self.app_keys_free(window) {
            return false;
        }
        self.actions.consumed.insert(event.keystroke.key.clone());
        if map && !event.is_held {
            self.open_pane_map(None, window, cx);
        } else if !event.is_held {
            let corner = gpui::point(gpui::px(0.), gpui::px(0.));
            let anchor = self.search_anchor(corner);
            self.open_sidebar_search(anchor, window, cx);
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
        true
    }
}
