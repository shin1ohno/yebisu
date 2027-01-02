//! L2b: hardware keys while a sheet the footer opened is on screen.
//!
//! Review cf8bbcccc2164abe F1 and amendment A6: the Hosts sheet opens over a
//! connected terminal, and the terminal's key handler and text input follow
//! `terminal_focus`. While the sheet is open the keys belong to the sheet,
//! so footer Hosts moves the window focus to the sheet's own focus handle
//! (`Smoke::focus`, the handle the sheet tracks and its host field reads)
//! and does the clean-up `begin_settings_modal` does. The terminal's
//! `on_key_down` sits on the `terminal_focus` path, and the terminal
//! registers its text input only while `terminal_focus` is focused, so
//! neither KeyDown nor typed text reaches the remote shell. Closing the
//! sheet gives the focus and the keyboard back as `end_settings_modal` does.
//! `input_modal` is the guard the integrator patch puts where input code
//! checked only `settings_modal` (A6 item 1).
use crate::app::Smoke;
use gpui::{Context, Window};

/// Who receives a hardware key now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyOwner {
    Terminal,
    HostsSheet,
    NewSpaceSheet,
    SettingsSheet,
    ForwardSheet,
    /// A window of a host in place of the terminal (`shell/remote_window.rs`).
    /// A sheet over it owns the keys before it does.
    RemoteWindow,
}

impl Smoke {
    pub(crate) fn key_owner(&self) -> KeyOwner {
        if self.settings_modal {
            KeyOwner::SettingsSheet
        } else if self.hosts_sheet_modal() {
            KeyOwner::HostsSheet
        } else if self.forward_sheet_open() {
            KeyOwner::ForwardSheet
        } else if self.new_space_open() {
            KeyOwner::NewSpaceSheet
        } else if self.remote_window_open() {
            KeyOwner::RemoteWindow
        } else {
            KeyOwner::Terminal
        }
    }

    /// Whether a sheet or a remote window owns input over the terminal.
    pub(crate) fn input_modal(&self) -> bool {
        self.key_owner() != KeyOwner::Terminal
    }

    /// Whether typed text (IME, `insertText:`) belongs to the terminal: a
    /// terminal is open and neither Hosts, the forward sheet, New space nor a
    /// remote window covers it.
    pub(crate) fn terminal_owns_text_input(&self) -> bool {
        self.terminal.open
            && !self.hosts_sheet_modal()
            && !self.forward_sheet_open()
            && !self.new_space_open()
            && !self.remote_window_open()
    }

    /// Footer Hosts opened the sheet: give it the window focus and take the
    /// terminal's input away, as `begin_settings_modal` does (A6 item 2).
    pub(crate) fn hand_keys_to_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_owner() != KeyOwner::HostsSheet || self.terminal_owns_text_input() {
            return;
        }
        self.take_terminal_input();
        self.focus.focus(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// The forward sheet opened (issue 140): its port field takes the
    /// window focus and the terminal's input goes away, as for Hosts.
    pub(crate) fn hand_keys_to_forward_sheet(
        &mut self,
        field: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.key_owner() != KeyOwner::ForwardSheet || self.terminal_owns_text_input() {
            return;
        }
        self.take_terminal_input();
        field.focus(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// A remote window opened in place of the terminal: it holds the window
    /// focus and hears every key.
    pub(crate) fn hand_keys_to_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_owner() != KeyOwner::RemoteWindow || self.terminal_owns_text_input() {
            return;
        }
        self.take_terminal_input();
        self.focus_remote_window(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// Gives the remote window the focus, and the keyboard if it wants it.
    fn focus_remote_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(surface) = self.remote_surface().cloned() {
            surface.update(cx, |surface, cx| surface.take_keys(window, cx));
        }
    }

    /// A sheet over a remote window closed: the window has the keys again.
    /// False when none is open, or another sheet still has them.
    pub(crate) fn return_keys_to_remote(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let owns = self.key_owner() == KeyOwner::RemoteWindow;
        if owns {
            self.focus_remote_window(window, cx);
        }
        owns
    }

    /// What every sheet over a terminal does before it takes the keys.
    fn take_terminal_input(&mut self) {
        if let Some(core) = &self.terminal.core {
            core.invalidate_input();
        }
        self.actions.palette.retire();
        self.actions.consumed.clear();
        self.terminal.input.detach();
        self.terminal.input.fence();
        self.handoff.sync(None);
        self.handoff.cancel();
        self.handoff.select_mode = false;
        self.terminal.needs_focus = false;
    }

    /// Gives a terminal that can take input the focus and the keyboard when
    /// the sheet over it has closed, and says whether it did. Present state
    /// decides; what was so when the sheet opened does not.
    ///
    /// The sheet took the input state away, so a busy mailbox leaves nothing
    /// to decide from. The terminal then gets the keys with the next render
    /// that can read it (`restore_pending_terminal_keys`). Without that the
    /// keys went nowhere until a tap when a frame came in at that moment
    /// (hosted CI, 6802173a).
    pub(crate) fn terminal_takes_keys(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        reason: &'static str,
    ) -> bool {
        let read = self.read_terminal_input();
        if !self.terminal.open || !self.terminal.input.ready {
            self.terminal.restore_keys |= self.terminal.open && !read;
            return false;
        }
        self.terminal_focus.focus(window, cx);
        // GPUI focus alone did not give the native text responder back:
        // after Settings closed, keys typed without touching the terminal
        // were lost until a tap (owner device check of 153c583, R7/R8).
        // Ask for it as a tap does (handoff_view.rs).
        self.request_terminal_keyboard(window, reason);
        // The sheet's fence waits for a fresh key press, which a software
        // keyboard never sends; native retirement releases it without a
        // tap (TerminalInput::fence, native_retirement.rs).
        self.request_text_retirement();
        true
    }

    /// The Hosts sheet over a terminal closed: the terminal gets the focus
    /// and the keyboard back, as after `end_settings_modal` (A6 item 3).
    pub(crate) fn return_keys_to_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.return_keys_to_remote(window, cx) || self.key_owner() != KeyOwner::Terminal {
            return;
        }
        if !self.terminal_takes_keys(window, cx, "hosts-close") {
            if let Some(bar) = &self.find {
                // The find bar was open under the sheet: its field takes the
                // keys again, as when the bar opened (find_view.rs; review
                // 87cd S1).
                bar.focus_handle().focus(window, cx);
                window.request_virtual_keyboard();
            } else {
                self.focus.focus(window, cx);
            }
        }
        window.notify_text_input_changed(self.active_focus());
        cx.notify();
    }
}
