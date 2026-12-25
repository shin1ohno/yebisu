//! A program's request for the iPad's clipboard (OSC 52 `?`), as Neovim makes
//! one to paste over SSH. It is answered only when the user allowed it in
//! Settings, only for a pane drawn in the open Herdr 2 terminal with nothing
//! over it, and only while the app is the one in use: what is copied in
//! another app is not the program's. Every other request is forgotten.
//! Herdr 1's daemon keeps these requests to itself.
use super::copies::Copies;
use crate::{app::Smoke, osc52::MAX_TEXT_BYTES, terminal::InputTarget};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{AppLifecyclePhase, Context};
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
    /// As `Smoke::copies`, but by the phases themselves: an inactive app and
    /// a minimised Mac window still take copies, and answer nothing.
    app: Copies,
}

impl ClipboardReads {
    pub(crate) fn lifecycle(&mut self, phase: AppLifecyclePhase) {
        self.app = match (phase, self.app) {
            (AppLifecyclePhase::Active, Copies::Away) => Copies::Returned,
            (AppLifecyclePhase::Active | AppLifecyclePhase::Foreground, now) => now,
            _ => Copies::Away,
        };
    }
}

impl Smoke {
    /// Every poll of the open terminal, before its update is taken: what was
    /// asked for while the app was not in use is forgotten.
    pub(super) fn settle_clipboard_reads(&mut self) {
        if self.clipboard_reads.app == Copies::Returned && self.terminal.link.drop_asks() {
            self.clipboard_reads.app = Copies::Write;
        }
    }

    /// Whether something without a sheet's hold on the keys hides the
    /// terminal, as for reading an agent (`Smoke::viewed_agents`): a list or
    /// the mods over it, or a window too small to draw it.
    fn listed_over_terminal(&self) -> bool {
        self.compact_panel_open()
            || self.inbox_drawer_open()
            || self.shell.fit.mods_open
            || self.shell.fit.too_small.is_some()
    }

    /// Answers the panes in `asks`, the ones the update just taken names.
    pub(super) fn answer_clipboard_reads(&mut self, mut asks: Vec<String>, cx: &mut Context<Self>) {
        // A zoomed or narrow tab draws one of its panes.
        let drawn = self.terminal.live.surface.as_ref();
        asks.retain(|id| drawn.is_some_and(|s| s.panes.iter().any(|p| p.pane_id == *id)));
        if asks.is_empty()
            || !self.clipboard_reads.allowed
            || self.clipboard_reads.app != Copies::Write
            || self.terminal_covered()
            || self.listed_over_terminal()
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
        self.clipboard_reads.last = Some(Instant::now());
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        if text.len() > MAX_TEXT_BYTES {
            return;
        }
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
