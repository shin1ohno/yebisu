//! The Inbox view of the sidebar, unread marks, row swipes' actions and Esc to
//! an agent that is not focused (docs/parity.md). The rules are in
//! `yebisu_parity::inbox`.
use crate::app::Smoke;
use gpui::Context;

/// What the Inbox keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct InboxState {}

impl Smoke {
    /// Runs on the 33 ms app timer.
    pub(crate) fn poll_inbox(&mut self, _cx: &mut Context<Self>) {}
}
