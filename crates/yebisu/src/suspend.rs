//! What Background gives up (`reconnect.rs` decides when): every view's
//! link, held input and Herdr 2 session. No I/O beyond the links' own
//! disconnects, which never wait.
use crate::{
    app::Smoke,
    hosts::mutants::{Mutant, mutated},
    live::Live,
};
use std::sync::{Arc, Mutex};

impl Smoke {
    /// Every view's link, at a Background without a grace, at the grace's
    /// end (`background_grace.rs`) and at Disconnected.
    pub(crate) fn suspend_links(&mut self) {
        self.handoff.cancel();
        self.handoff.selection = None;
        self.terminal.reconnect.suspended = true;
        self.suspend_hidden();
        self.suspend_selected();
    }

    /// The hidden views: each keeps its last Live, paused, and the Herdr 2
    /// space to dial on the return. One carried by ET keeps its link
    /// (`et/park.rs`).
    pub(crate) fn suspend_hidden(&mut self) {
        for terminal in self
            .board
            .hidden
            .values_mut()
            .chain(self.board.hidden_core.values_mut())
        {
            if crate::et::park::parks(terminal) {
                continue;
            }
            terminal.reconnect_pending = false;
            let held = terminal.core.take().map(|core| core.name().to_owned());
            // A view opened by auto-connect that still waits for its
            // space (`core_redial`) keeps it.
            terminal.reconnect.core_session_on_return = if terminal.auto_connected {
                held.or_else(|| terminal.reconnect.core_session_on_return.take())
            } else {
                held
            };
            if !mutated(Mutant::SuspendKeepsLinks) {
                terminal.link.pause();
            }
            terminal.input.detach();
            terminal.live.connected = false;
            terminal.restore_stop_reason();
            if terminal.live.version_mismatch.get().is_none() {
                terminal.live.status = "Paused".into();
            }
            terminal.reconnect.suspended = true;
            terminal.navigating = None;
            terminal.switch.disconnected();
            terminal.link.inbox = Arc::new(Mutex::new(terminal.live.clone()));
        }
    }

    /// The selected view: its Live starts over, so no input reaches a
    /// destination of the old connection. One carried by ET keeps its link
    /// (`et/park.rs`).
    pub(crate) fn suspend_selected(&mut self) {
        if !self.terminal.open && self.terminal.reconnect.target.is_empty() {
            return;
        }
        if crate::et::park::parks(&mut self.terminal) {
            return;
        }
        let mismatch = self.terminal.link.stop_reason.clone();
        self.terminal.reconnect_pending = false;
        self.terminal.core.take();
        if !mutated(Mutant::SuspendKeepsLinks) {
            self.terminal.link.pause();
        }
        self.terminal
            .input
            .sync(&Live::default(), self.terminal.link.generation, None);
        // Only the frame stays on screen while the return dials again: the
        // Live, and with it any input destination, starts over.
        self.terminal.retain_frame(self.board.selection);
        if !mutated(Mutant::RetainKeepsLive) {
            self.terminal.live = Live::default();
        }
        self.terminal.live.version_mismatch = mismatch;
        self.terminal.live.status = "Paused · input discarded · reconnect on return".into();
        self.terminal.restore_stop_reason();
        self.terminal.link.inbox = Arc::new(Mutex::new(self.terminal.live.clone()));
        self.terminal.size = None;
        self.terminal.switch.disconnected();
    }
}

// mutants::with is a host-test seam (hosts/mutants.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "suspend_tests.rs"]
mod tests;
