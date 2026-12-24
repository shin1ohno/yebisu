//! Compose: a longer text, photos and dictation, sent as one paste
//! (docs/parity.md). The rules are in `yebisu_parity::compose`.
use crate::app::Smoke;
use gpui::{AnyElement, Context, Window};

/// The open sheet, the drafts and the message on its way.
#[derive(Debug, Default)]
pub(crate) struct ComposeState {}

impl Smoke {
    /// Runs on the 33 ms app timer.
    pub(crate) fn poll_compose(&mut self, _cx: &mut Context<Self>) {}

    pub(crate) fn render_compose(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }
}
