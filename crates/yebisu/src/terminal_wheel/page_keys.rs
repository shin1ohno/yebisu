//! Page Up and Page Down through a pane's history, with Settings › Input ›
//! Page Up and Page Down: Scroll history (issue 160). A program that reads
//! the mouse, or a pane with no history, as on the alternate screen, still
//! gets the keys. Whether a pager on the ordinary screen (`git log`) wants
//! them no Herdr says, so the keys are the program's by default.
use crate::{app::Smoke, terminal::InputTarget};
use gpui::Keystroke;

impl Smoke {
    /// Scrolls the focused pane a page, unless `key` is for its program.
    pub(crate) fn page_key(&mut self, key: &Keystroke) -> bool {
        let up = match key.key.as_str() {
            "pageup" => true,
            "pagedown" => false,
            _ => return false,
        };
        if !self.feel.page_keys_scroll
            || key.modifiers.modified()
            || !self.terminal.input.composition.text.is_empty()
        {
            return false;
        }
        let destination = self.terminal.input.destination.as_ref();
        let Some(InputTarget::Pane(id)) = destination.map(|to| to.target.clone()) else {
            return false;
        };
        let surface = self.terminal.live.surface.as_ref();
        let Some(scroll) = surface
            .and_then(|surface| surface.panes.iter().find(|pane| pane.pane_id == id))
            .filter(|pane| !pane.mouse_reporting && !pane.alternate_screen_active)
            .and_then(|pane| pane.scroll)
            .filter(|scroll| scroll.max_offset_from_bottom > 0)
        else {
            return false;
        };
        // Lines, not a place: a second press may come before the first shows.
        let page = scroll.viewport_rows;
        let (from, to) = if up { (0, page) } else { (page, 0) };
        self.scroll_by_wheel(&id, from, to)
    }
}
