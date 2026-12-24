//! A tab drawn as a small map of its panes, and the sheet with every pane
//! live (docs/parity.md). The geometry is in `yebisu_parity::map`.
use crate::app::Smoke;
use gpui::{AnyElement, Context, Window};

pub(crate) mod mini;
pub(crate) mod model;

/// The open pane map.
#[derive(Debug, Default)]
pub(crate) struct PaneMapState {
    pub(crate) layouts: model::Layouts,
}

impl Smoke {
    /// Runs on the 33 ms app timer.
    pub(crate) fn poll_pane_map(&mut self, cx: &mut Context<Self>) {
        self.note_layout();
        self.note_recent(cx);
    }

    pub(crate) fn render_pane_map(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }
}

#[cfg(test)]
#[path = "pane_map_tests.rs"]
mod tests;
