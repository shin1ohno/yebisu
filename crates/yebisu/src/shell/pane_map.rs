//! A tab drawn as a small map of its panes, and the sheet with every pane
//! live (docs/parity.md). The geometry is in `yebisu_parity::map`.
use crate::app::Smoke;
use gpui::Context;

mod button;
pub(crate) mod mini;
pub(crate) mod model;
mod paint;
pub(crate) mod sheet;
mod size_chip;

/// The open pane map.
#[derive(Debug, Default)]
pub(crate) struct PaneMapState {
    pub(crate) layouts: model::Layouts,
    pub(crate) open: Option<sheet::OpenMap>,
    /// The terminal to look at once no panel or sheet is in the way.
    peek: Option<sheet::Peek>,
    /// The app is not on the screen: nothing is watched for the sheet.
    away: bool,
    /// The sheet closed without a tap; the terminal gets its keys back with
    /// the next frame.
    closed_itself: bool,
}

impl Smoke {
    /// Runs on the 33 ms app timer.
    pub(crate) fn poll_pane_map(&mut self, cx: &mut Context<Self>) {
        self.note_layout();
        self.note_recent(cx);
        self.poll_pane_map_sheet(cx);
    }
}

#[cfg(test)]
#[path = "pane_map_tests.rs"]
mod tests;
