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
use gpui::{App, Context, Window};

/// Who receives a hardware key now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyOwner {
    Terminal,
    HostsSheet,
    NewSpaceSheet,
    SettingsSheet,
    ForwardSheet,
    /// A question about closing something (`close_ask.rs`).
    CloseQuestion,
    ComposeSheet,
    PaneMap,
    Changes,
    Prompt,
    /// Files of the host (`files_sheet.rs`).
    FilesSheet,
}

impl Smoke {
    pub(crate) fn key_owner(&self) -> KeyOwner {
        if self.settings_modal {
            KeyOwner::SettingsSheet
        } else if self.hosts_sheet_modal() {
            KeyOwner::HostsSheet
        } else if self.forward_sheet_open() {
            KeyOwner::ForwardSheet
        } else if self.compose_open() {
            KeyOwner::ComposeSheet
        } else if self.changes_open() {
            KeyOwner::Changes
        } else if self.prompt_open() {
            KeyOwner::Prompt
        } else if self.files_sheet_open() {
            KeyOwner::FilesSheet
        } else if self.new_space_open() {
            KeyOwner::NewSpaceSheet
        } else if self.close_question_open() {
            KeyOwner::CloseQuestion
        } else if self.pane_map_open() {
            KeyOwner::PaneMap
        } else {
            KeyOwner::Terminal
        }
    }

    /// Whether a sheet owns input over the terminal.
    pub(crate) fn input_modal(&self) -> bool {
        self.key_owner() != KeyOwner::Terminal
    }

    /// Whether something other than the terminal has the keyboard: a sheet,
    /// Find, the search or rename field, or a mod. No pane is drawn as the
    /// one typing goes to then (herdr-app #362). `focus` belongs to the
    /// sheets; without one it has no keys, and the terminal is next. The
    /// palette's commands act on the focused pane, so its border stays while
    /// the palette is open (herdr-app #1351).
    pub(crate) fn keys_elsewhere(&self, window: &Window, cx: &App) -> bool {
        if self.input_modal() || self.find.is_some() || self.search_open() || self.rename_open() {
            return true;
        }
        !self.actions.palette.is_open()
            && window
                .focused(cx)
                .is_some_and(|focus| focus != self.terminal_focus && focus != self.focus)
    }

    /// Whether typed text (IME, `insertText:`) belongs to the terminal: a
    /// terminal is open and neither Hosts, the forward sheet, Compose, Changes, a file
    /// of the host nor New space covers it.
    pub(crate) fn terminal_owns_text_input(&self) -> bool {
        self.terminal.open
            && !self.hosts_sheet_modal()
            && !self.forward_sheet_open()
            && !self.compose_open()
            && !self.changes_open()
            && !self.prompt_open()
            && !self.files_sheet_open()
            && !self.new_space_open()
            && !self.close_question_open()
            && !self.pane_map_open()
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

    /// The forward sheet (issue 140) or the files sheet opened: its port
    /// field, or the sheet itself, takes the window focus and the terminal's
    /// input goes away, as for Hosts.
    pub(crate) fn hand_keys_to_forward_sheet(
        &mut self,
        field: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hand_keys_to_field(KeyOwner::ForwardSheet, field, window, cx);
    }

    /// The compose sheet opened: its message field takes the keys, the same.
    pub(crate) fn hand_keys_to_compose(
        &mut self,
        field: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hand_keys_to_field(KeyOwner::ComposeSheet, field, window, cx);
    }

    /// The files sheet opened: it takes the keys itself.
    pub(crate) fn hand_keys_to_files_sheet(
        &mut self,
        sheet: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hand_keys_to_field(KeyOwner::FilesSheet, sheet, window, cx);
    }

    fn hand_keys_to_field(
        &mut self,
        sheet: KeyOwner,
        field: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.key_owner() != sheet || self.terminal_owns_text_input() {
            return;
        }
        self.take_terminal_input();
        field.focus(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// The pane map opened: it takes the keys as the Hosts sheet does, so
    /// that nothing typed while looking reaches a terminal.
    pub(crate) fn hand_keys_to_pane_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_owner() != KeyOwner::PaneMap || self.terminal_owns_text_input() {
            return;
        }
        self.take_terminal_input();
        self.focus.focus(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// The Changes view opened: it takes the window focus, and with it the
    /// keys, as the forward sheet does; it has no text field.
    pub(crate) fn hand_keys_to_changes(
        &mut self,
        view: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.key_owner() != KeyOwner::Changes || self.terminal_owns_text_input() {
            return;
        }
        self.take_terminal_input();
        view.focus(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// A prompt opened: its first field takes the keys.
    pub(crate) fn hand_keys_to_prompt(
        &mut self,
        field: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.key_owner() != KeyOwner::Prompt || self.terminal_owns_text_input() {
            return;
        }
        self.take_terminal_input();
        field.focus(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// What every sheet over a terminal does before it takes the keys.
    pub(crate) fn take_terminal_input(&mut self) {
        if let Some(core) = &self.terminal.core {
            core.invalidate_input();
        }
        self.actions.palette.retire();
        self.actions.consumed.clear();
        self.terminal.input.detach();
        self.terminal.input.fence();
        self.sync_stamp(None);
        self.handoff.cancel();
        self.handoff.select_mode = false;
        self.terminal.needs_focus = false;
    }

    /// The Hosts sheet over a terminal closed: the terminal gets the focus
    /// and the keyboard back, as after `end_settings_modal` (A6 item 3).
    pub(crate) fn return_keys_to_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_owner() != KeyOwner::Terminal {
            return;
        }
        self.refresh_terminal_input();
        if self.terminal.open && self.terminal.input.ready {
            self.terminal_focus.focus(window, cx);
            self.request_terminal_keyboard(window, "hosts-close");
            self.request_text_retirement();
        } else if let Some(bar) = &self.find {
            // The find bar was open under the sheet: its field takes the keys
            // again, as when the bar opened (find_view.rs; review 87cd S1).
            bar.focus_handle().focus(window, cx);
            window.request_virtual_keyboard();
        } else {
            self.focus.focus(window, cx);
            // As `end_settings_modal`: with the first frame that says where.
            self.terminal.restore_keys = self.terminal.open;
        }
        window.notify_text_input_changed(self.active_focus());
        cx.notify();
    }
}
