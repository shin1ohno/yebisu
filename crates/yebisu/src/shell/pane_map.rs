//! A tab drawn as a small map of its panes, and the sheet with every pane
//! live (docs/parity.md). The geometry is in `yebisu_parity::map`.
use crate::app::Smoke;
use gpui::{AnyElement, Context, Window};

/// The open pane map.
#[derive(Debug, Default)]
pub(crate) struct PaneMapState {}

impl Smoke {
    /// Runs on the 33 ms app timer.
    pub(crate) fn poll_pane_map(&mut self, _cx: &mut Context<Self>) {}

    pub(crate) fn render_pane_map(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }
}
