//! A program's request for the iPad's clipboard (OSC 52 `?`), as Neovim makes
//! one to paste over SSH. It is answered only when the user allowed it in
//! Settings, only for a pane of the drawn tab of the open Herdr 2 terminal,
//! and only while the app is on screen; every other request is forgotten.
//! Herdr 1's daemon keeps these requests to itself.
use super::copies::Copies;
use crate::{app::Smoke, osc52::MAX_TEXT_BYTES, terminal::InputTarget};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::Context;
use sheprd_client::protocol::ClientPaneInputEvent;
use std::time::{Duration, Instant};

/// The least time between two answers: a program that keeps asking does not
/// keep the UI thread at the clipboard.
const APART: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(crate) struct ClipboardReads {
    /// Settings › Input; off until the user turns it on.
    pub(crate) allowed: bool,
    last: Option<Instant>,
}

impl Smoke {
    /// Answers the panes in `asks`, the ones the update just taken names.
    pub(super) fn answer_clipboard_reads(&mut self, asks: Vec<String>, cx: &mut Context<Self>) {
        if asks.is_empty()
            || !self.clipboard_reads.allowed
            || self.copies != Copies::Write
            || self.terminal.core.is_none()
            || self
                .clipboard_reads
                .last
                .is_some_and(|last| last.elapsed() < APART)
        {
            return;
        }
        let Some(destination) =
            crate::terminal_input::destination(&self.terminal.live, self.terminal.link.generation)
        else {
            return;
        };
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        if text.len() > MAX_TEXT_BYTES {
            return;
        }
        self.clipboard_reads.last = Some(Instant::now());
        // The bytes a terminal answers with, not a paste: committed text goes
        // to the program as it is.
        let answer =
            ClientPaneInputEvent::TextCommit(format!("\x1b]52;c;{}\x07", STANDARD.encode(text)));
        for pane in asks {
            let target = InputTarget::Pane(pane);
            if let Err(error) = self.send_wheel(&destination, &target, vec![answer.clone()]) {
                tracing::debug!(%error, "clipboard read not answered");
            }
        }
    }
}

// The background grace's seams are host-test only (grace.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "clipboard_reads_tests.rs"]
mod tests;
