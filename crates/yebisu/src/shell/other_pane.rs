//! What the column says while the tab in use has no terminal, only panes
//! the official app draws (herdr-app #1210).
use crate::app::Smoke;
use crate::shell::style::{color, metric, text};
use crate::shell::text_size::TextPoints as _;
use gpui::{AnyElement, div, prelude::*, px, rgb};

impl Smoke {
    /// The panes of the drawn tab that only the computer shows, when it has
    /// no other; `None` for every tab with a terminal.
    pub(crate) fn other_panes_shown(&self) -> Option<String> {
        if !self.terminal.core_mode || !self.terminal.live.connected {
            return None;
        }
        let tab = self.core_tabs().into_iter().find(|tab| tab.active)?;
        let shown = tab.panes.is_empty() && !tab.blocks.others.is_empty();
        shown.then(|| tab.blocks.others_line())
    }

    pub(crate) fn render_other_panes(&self) -> Option<AnyElement> {
        let names = self.other_panes_shown()?;
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(metric::INLINE_GAP))
                .px(px(metric::SIDE))
                .debug_selector(|| "other-panes".into())
                .child(names)
                .child(
                    div()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(ONLY_THERE),
                )
                .into_any_element(),
        )
    }
}

pub(crate) const ONLY_THERE: &str = "Shown in herdr-app on the computer";

#[cfg(test)]
#[path = "other_pane_tests.rs"]
mod tests;
