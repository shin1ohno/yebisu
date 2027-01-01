pub(crate) mod unfinished;

use crate::shell::text_size::TextPoints as _;
use crate::{
    actions::herdr_keys::Route, app::Smoke, settings_pages::toolbar_sync::ToolbarSetting,
    terminal_input::GeneratedInput,
};
use gpui::{
    AnyElement, Context, KeyDownEvent, KeyUpEvent, Keystroke, ModifiersChangedEvent, Window, div,
    prelude::*, rgb,
};

pub(crate) fn is_settings_shortcut(key: &Keystroke) -> bool {
    key.key == "," && key.modifiers.platform && key.modifiers.number_of_modifiers() == 1
}

#[path = "terminal_controls/clipboard.rs"]
pub(crate) mod clipboard;

impl Smoke {
    pub(crate) fn publish_native_edits(&mut self, window: &Window) {
        let availability = self.native_edit_availability(window);
        self.edit_menu_check(window);
        self.edit_menu
            .presenter
            .publish(window.window_handle(), availability);
    }

    pub(crate) fn native_edit_availability(
        &mut self,
        window: &Window,
    ) -> Option<crate::edit_menu::Availability> {
        self.refresh_terminal_input();
        self.sync_handoff();
        // While the search field holds focus, publish no window-wide policy:
        // the terminal's explicit Edit policy (Cut only with a terminal
        // selection) would otherwise refuse the field's own Cut, Copy and
        // Paste, and the SDK's default text-input rules apply instead.
        // The message field of the compose sheet has the same rights.
        if !self.terminal.open
            || self.compose_open()
            || self
                .find
                .as_ref()
                .is_some_and(|bar| bar.owns_text_editing(window))
            || self
                .actions
                .palette
                .session
                .as_ref()
                .is_some_and(|session| session.focus.is_focused(window))
        {
            return None;
        }
        Some({
            let focused = !self.input_modal()
                && self.terminal_focus.is_focused(window)
                && self.terminal.navigating.is_none()
                && !self.actions.palette.is_open()
                && !self.terminal.reconnect.suspended
                && self.handoff.stamp.is_some();
            let copy = focused
                && self
                    .copyable_selection()
                    .and_then(crate::handoff::Selection::text)
                    .is_some();
            crate::edit_menu::Availability {
                copy,
                // Preserve D3: Cut copies terminal cells without deleting them.
                cut: copy,
                // A paste during a resize waits in line (`clipboard.rs`).
                paste: focused
                    && self.terminal.input.destination.is_some()
                    && !self.terminal.input.holds_size()
                    && self.handoff.workers == 0
                    && self
                        .handoff
                        .core_ticket
                        .as_ref()
                        .is_none_or(|ticket| ticket.is_finished()),
                select_all: focused && self.edit_menu.offers_all && self.shown_text().is_some(),
            }
        })
    }

    /// Ask UIKit for the terminal's text responder, as a tap on the terminal
    /// does; with a hardware keyboard no software keyboard appears. Recorded
    /// so host tests and the Simulator checks see the request.
    pub(crate) fn request_terminal_keyboard(&self, window: &Window, reason: &'static str) {
        let request = Window::request_virtual_keyboard;
        #[cfg(test)]
        let request = keyboard_requests::observe(request);
        request(window);
        self.observation
            .record(serde_json::json!({"kind": "keyboard-request", "reason": reason}));
    }

    /// Gives the terminal its input destination, focus and text responder
    /// back, as a tap on it does. A chrome tap dismisses the keyboard and a
    /// switch detaches input; without this, typing after either went nowhere
    /// on a Mac until the terminal was clicked.
    ///
    /// A destination is enough: `ready` also waits for the surface to match
    /// the requested size, and input typed meanwhile queues in order behind
    /// that resize (`TerminalInput::next`). Waiting for `ready` here left the
    /// terminal unfocused after a palette closed during a resize, so the
    /// first keys went nowhere (hosted CI, PR 307 at 2e23a73).
    ///
    /// A restore that asked for the keyboard also settles one left pending
    /// (`restore_keys`): a palette close otherwise asked again from the next
    /// render as "switch-restore", two requests in one turn. One request is
    /// all a close needs. The single request does not remove the Simulator's
    /// 60 s idle stall (docs/ci-simulator.md, "Palette idle stall").
    pub(crate) fn restore_terminal_keys(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        reason: &'static str,
    ) {
        self.refresh_terminal_input();
        if self.terminal.open && self.terminal.input.destination.is_some() {
            self.terminal_focus.focus(window, cx);
            self.request_terminal_keyboard(window, reason);
            self.terminal.restore_keys = false;
            self.request_text_retirement();
        }
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// Runs a restore a switch or a finished navigation left pending
    /// (`TerminalView::restore_keys`) once nothing else owns the keys.
    pub(crate) fn restore_pending_terminal_keys(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.terminal.restore_keys
            || !window.is_window_active()
            || self.terminal.navigating.is_some()
            || self.find.is_some()
            || self.input_modal()
            || self.actions.palette.is_open()
        {
            return;
        }
        self.refresh_terminal_input();
        if !self.terminal.open || !self.terminal.live.connected || !self.terminal.input.ready {
            return;
        }
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if self.actions.palette.retiring.is_some() {
            self.observation.record(serde_json::json!({"kind":"palette-restore-attempt", "connected":self.terminal.live.connected,
                "ready":self.terminal.input.ready,"reason":self.retirement.reason,"native":self.native_retirement_status(),
                "generation":self.terminal.link.generation}));
        }
        self.terminal.restore_keys = false;
        self.restore_terminal_keys(window, cx, "switch-restore");
    }
    /// The status sits in the toolbar's wrapping row (terminal_view.rs): a
    /// longer text moves onto a second row and shrinks the terminal, and that
    /// resize clears a selection. PR 40's "Selection active · press a terminal
    /// key or turn Select off to type" did so the moment a selection began
    /// (SH1-152 Simulator check, CI run 44048410658: 407 to 373 px). Keep the
    /// P13 texts; an active discard fence shows its reason, not a historical
    /// composition event.
    pub(crate) fn terminal_status(&self) -> String {
        if self.terminal.navigating.is_some() {
            return "Navigating… · input paused".into();
        }
        if let Some(reason) = self.find_keyboard_status() {
            return reason.into();
        }
        if let Some(status) = &self.actions.key_status
            && status.current(&self.terminal, self.board.selection)
        {
            return status.text.clone();
        }
        // #270: a field that closed under the user holds typing until a tap.
        if self.terminal.live.connected
            && let Some(reason) = self.terminal.input.held_until_tap()
        {
            return format!("{reason} · tap terminal to type");
        }
        if self.terminal.live.connected && self.terminal.input.requires_gesture() {
            if let Some(reason) = self.retirement.reason {
                return reason.into();
            }
            #[cfg(target_os = "ios")]
            if let Some(status) = self.native_retirement_status() {
                return status.into();
            }
            return "Text input paused · tap terminal to type".into();
        }
        if self.terminal.live.status.is_empty() {
            return "Connecting…".into();
        }
        self.terminal.live.status.clone()
    }

    pub(crate) fn refresh_terminal_input(&mut self) {
        // A host switch must not encode keys with the new view's defaults.
        self.sync_input_settings();
        let modal = self.input_modal();
        let terminal = &mut self.terminal;
        if modal
            || self.find.is_some()
            || terminal.navigating.is_some()
            || self.actions.palette.is_open()
        {
            terminal.input.detach();
            return;
        }
        // A busy mailbox means the reader or the core worker is publishing.
        // Keep the last observed state, as sync_handoff does: input generated
        // now still leaves in order, and each send path rechecks the target
        // (Link::send_verified, the core worker's destination check). Marking
        // input unready here held it behind later requests (P13 D5) and made
        // start_paste refuse a paste during a publication (L14).
        if let Ok(live) = terminal.link.inbox.try_lock() {
            terminal.input.guards_focus = !terminal.core_mode;
            terminal
                .input
                .sync(&live, terminal.link.generation, terminal.size);
        }
    }
    /// Sends `event`, or holds it behind a paste. Returns whether it was
    /// taken: what belongs after a refused event must not be sent.
    pub(crate) fn send_terminal(&mut self, event: GeneratedInput) -> bool {
        self.find_jump = None;
        self.deep_links.forget_waiting();
        if self.find.is_some() || self.find_handoff.paused {
            return false;
        }
        self.refresh_terminal_input();
        self.sync_handoff();
        if self.handoff.blocks_input() {
            return false;
        }
        // Text of the on-screen keyboard comes with no key press.
        self.terminal.blink.restart();
        if self.handoff.preparing {
            return self.hold_for_paste(event);
        }
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        let receipt = serde_json::json!({"kind":"terminal-input", "variant":match &event.event {
            sheprd_client::protocol::ClientPaneInputEvent::Paste(_) => "Paste",
            sheprd_client::protocol::ClientPaneInputEvent::Key { .. } => "Key",
            sheprd_client::protocol::ClientPaneInputEvent::TextCommit(_) => "TextCommit",
            sheprd_client::protocol::ClientPaneInputEvent::Mouse { .. } => "Mouse",
        }, "terminal":match &event.destination.target { crate::terminal::InputTarget::Pane(id) | crate::terminal::InputTarget::Popup(id) => id },
        "mouse_kind":match &event.event { sheprd_client::protocol::ClientPaneInputEvent::Mouse { kind, .. } => Some(format!("{kind:?}")), _ => None },
        "lines":match &event.event { sheprd_client::protocol::ClientPaneInputEvent::Mouse { lines, .. } => Some(*lines), _ => None }});
        let typed = crate::terminal_view::typing_pulse::typed_pane(&event);
        let sent = event.clone();
        if !self.terminal.input.queue(event) {
            self.terminal.live.status = "Input refused: disconnected or queue full".into();
            return false;
        }
        self.note_resume_input(&sent);
        if let Some(pane) = typed {
            let now = std::time::Instant::now();
            self.terminal.typing_pulse.typed(pane, now);
        }
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        self.observation.record(receipt);
        self.flush_terminal();
        // A writer that failed has detached the input.
        self.terminal.input.destination.is_some()
    }
    pub(crate) fn flush_terminal(&mut self) {
        if self.find.is_some() || self.find_handoff.paused {
            return;
        }
        if self.input_modal()
            || self.terminal.navigating.is_some()
            || self.actions.palette.is_open()
        {
            self.terminal.input.detach();
            return;
        }
        while let Some(event) = self.terminal.input.next() {
            let Some(target) = &self.terminal.input.destination else {
                break;
            };
            let result = if let Some(core) = &self.terminal.core {
                core.send(crate::core::Command::Input(target.clone(), event.clone()))
            } else {
                self.terminal.link.send_verified(target, event.clone())
            };
            // A fast run (a text expander, dictation) filled the queue: keep
            // the rest in order for the next poll instead of dropping it.
            if matches!(result, Err(crate::Error::InputQueueFull)) {
                self.terminal.input.stall(event);
                break;
            }
            if let Err(error) = result {
                self.terminal.live.status = error.to_string();
                self.terminal.input.detach(); // Preserve an actual discard on writer failure.
                break;
            }
        }
    }
    pub(crate) fn open_settings_from_shortcut(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_settings_modal(window, cx);
    }

    pub(crate) fn terminal_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        crate::p11_observer::callback(
            &self.observation,
            if self.settings_modal {
                "terminal-modal"
            } else {
                "terminal"
            },
            "down",
        );
        if !self
            .actions
            .held_key
            .down(&event.keystroke.key, event.is_held)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.terminal_focus.is_focused(window) && is_settings_shortcut(&event.keystroke) {
            if !event.is_held {
                self.open_settings_from_shortcut(window, cx);
            }
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        // The modal (Settings or Hosts, A6) consumes every key before any
        // native edit routing below.
        if self.input_modal() {
            self.actions.host_keys.clear_press();
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            if std::env::var_os("YEBISU_P11_QA").is_some()
                && let Some(action) = herdr_uikit::native_edit_action()
            {
                self.observation
                    .record(serde_json::json!({"kind":"p11-native-blocked", "action":format!("{action:?}")}));
            }
            self.actions.consumed.insert(event.keystroke.key.clone());
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        // Search owns input while open, and the retirement fence holds every
        // terminal key, native Edit commands included, until it is released.
        if self.find.is_some() {
            self.actions.host_keys.clear_press();
            return;
        }
        // Every KeyDown of the press that closed search, held or not, stays
        // with the UI until that press ends (find/closing_press.rs).
        if self.closing_press_owns(event) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.find_handoff.paused {
            if self.terminal_focus.is_focused(window) {
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        // A held closing key is not a fresh gesture that can resume input.
        if self.terminal_focus.is_focused(window)
            && event.is_held
            && self.terminal.input.requires_gesture()
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        self.input_transition(|this| this.terminal_key_down_inner(event, window, cx))
    }
    fn terminal_key_down_inner(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.terminal_focus.is_focused(window) {
            self.actions.host_keys.clear_press();
            return;
        }
        self.terminal.blink.restart();
        if self.actions.palette.retiring.is_some()
            && (self.terminal.input.requires_gesture() || self.retirement.reason.is_some())
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        // An open link card: Escape only closes it; other keys close it
        // and go on as before (option B).
        if self.url_card_key(&event.keystroke.key, cx) || self.grip_key(&event.keystroke.key, cx) {
            self.actions.consumed.insert(event.keystroke.key.clone());
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if !event.is_held {
            self.actions.key_status = None;
        }
        #[cfg(target_os = "ios")]
        if let Some(action) = herdr_uikit::native_edit_action() {
            use crate::edit_menu::{EditAction, MenuToken};
            use herdr_uikit::NativeEditAction;
            #[cfg(target_abi = "sim")]
            if std::env::var_os("YEBISU_NATIVE_QA").is_some() {
                self.observation.record(serde_json::json!({
                    "kind":"native-consumer", "action":format!("{action:?}"), "modal":self.settings_modal
                }));
            }
            let token = herdr_uikit::native_edit_menu_token().map(MenuToken::Native);
            if token.is_some() || self.terminal_focus.is_focused(window) {
                let action = match action {
                    NativeEditAction::Copy => EditAction::Copy,
                    NativeEditAction::Cut => EditAction::Cut,
                    NativeEditAction::Paste => EditAction::Paste,
                    NativeEditAction::SelectAll => EditAction::SelectAll,
                };
                self.native_menu_action(action, token, window, cx);
                return;
            }
        }
        if !self.terminal_focus.is_focused(window) {
            return;
        }
        // Only repeats belong to the previous UI-owned press. A new press
        // recovers if its release was lost while another screen had focus.
        // Copy mode's own keys repeat (`copy_mode_key`).
        let repeats = self.handoff.copy_mode.is_some() && !event.keystroke.modifiers.platform;
        if !event.is_held || repeats {
            self.actions.consumed.remove(&event.keystroke.key);
        }
        if event.is_held && self.actions.consumed.contains(&event.keystroke.key) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        // Its release is done too.
        if self.press_latched_key(event, window, cx) {
            self.actions.consumed.insert(event.keystroke.key.clone());
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        let app_palette_key = ["cmd-shift-p", "cmd-/"].iter().any(|shortcut| {
            Keystroke::parse(shortcut).is_ok_and(|binding| {
                binding.key == event.keystroke.key && binding.modifiers == event.keystroke.modifiers
            })
        });
        if app_palette_key
            && crate::actions::catalog_context_available(&self.terminal)
            && !crate::actions::command_priority_masked(&self.terminal, &self.actions)
            && !self.input_modal()
            && self.find.is_none()
            && window.is_window_active()
        {
            self.actions.consumed.insert(event.keystroke.key.clone());
            if !event.is_held
                && let Err(error) =
                    self.toggle_palette_from(window, cx, crate::palette::Entry::Keyboard)
            {
                self.terminal.live.status = error.to_string();
            }
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if self.search_key(event, window, cx) {
            return;
        }
        if self.copy_mode_key(event, window, cx) {
            return;
        }
        if self.terminal.input.is_ime_newline(event) {
            self.actions.consumed.insert(event.keystroke.key.clone());
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        // Before Herdr's keys: the user gave this one to the input method.
        if !self.actions.host_keys.armed() && self.terminal.input.leaves_to_ime(event) {
            return;
        }
        let route = self.route_host_key(event, cx);
        let command = match route {
            Route::Consume(None) => {
                self.actions.consumed.insert(event.keystroke.key.clone());
                cx.stop_propagation();
                window.prevent_default();
                return;
            }
            Route::Consume(command) => command,
            Route::Native if !self.actions.herdr_prefix => {
                crate::actions::shortcut_candidate(&self.terminal, &self.actions, &event.keystroke)
                    // Palette application chords are handled above in both styles.
                    .filter(|command| {
                        !matches!(
                            command,
                            sheprd_commands::Command::Palette | sheprd_commands::Command::Keybinds
                        )
                    })
            }
            Route::Native | Route::Terminal | Route::Replay => None,
        };
        if !matches!(route, Route::Consume(_) | Route::Replay)
            && event.keystroke.modifiers.platform
            && (!self.actions.herdr_prefix || event.keystroke.modifiers.number_of_modifiers() == 1)
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.function
            && ((event.keystroke.key == "v" && !event.keystroke.modifiers.alt)
                || (event.keystroke.key == "a"
                    && !self.terminal.input.options.command_control
                    && event.keystroke.modifiers.number_of_modifiers() == 1)
                || (event.keystroke.key == "c" && !event.keystroke.modifiers.shift))
            && !(self.actions.terminal_priority && self.terminal.input.options.command_control)
        {
            if !event.is_held {
                if event.keystroke.key == "a" {
                    self.select_all(window, cx);
                } else if event.keystroke.key == "c" {
                    if event.keystroke.modifiers.alt {
                        self.copy_selection_as_one_line(cx);
                    } else {
                        self.copy_selection(cx);
                    }
                } else {
                    self.start_paste(event.keystroke.modifiers.shift, cx);
                }
            }
            self.actions.consumed.insert(event.keystroke.key.clone());
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if let Some(command) = command {
            let herdr = matches!(route, Route::Consume(_));
            if self.run_key_command(command, herdr, event.is_held, window, cx) {
                self.actions.consumed.insert(event.keystroke.key.clone());
            }
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if !event.is_held
            && !matches!(route, Route::Replay)
            && (self.copy_for_pc_chord(&event.keystroke, cx)
                || self.paste_for_control_v(&event.keystroke, cx))
        {
            self.actions.consumed.insert(event.keystroke.key.clone());
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        // A mod's own keys come after every binding of the host and the app.
        if !event.is_held
            && matches!(route, Route::Native | Route::Terminal)
            && self.run_mod_key(&event.keystroke)
        {
            self.actions.consumed.insert(event.keystroke.key.clone());
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        self.refresh_terminal_input();
        self.sync_handoff();
        // An old held key cannot end a new selection.
        if event.is_held && self.handoff.blocks_input() {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.page_key(&event.keystroke) {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        let input = self
            .terminal
            .input
            .key_down(event, self.terminal.input.report_all);
        // A control key that cannot reach the terminal leaves why (D1, D2).
        if let Some(dropped) = self.terminal.input.key_drop(event, input.is_some()) {
            self.terminal
                .input
                .report_key_drop(dropped, &self.observation);
        }
        let modifiers = event.keystroke.modifiers;
        let printable = !(modifiers.control || modifiers.platform || modifiers.function);
        // A fresh key ends Select. GPUI declines a printable key and UIKit
        // types it through insertText, so that text must not meet the
        // selection gate either (SH1-156).
        if !event.is_held && (input.is_some() || printable) {
            self.handoff.resume_typing();
        }
        if let Some(input) = input {
            self.send_terminal(input);
            cx.stop_propagation();
            window.prevent_default();
            window.notify_text_input_changed(&self.terminal_focus);
            cx.notify();
        }
    }
    pub(crate) fn herdr_prefix_context(&self) -> bool {
        self.actions.herdr_prefix
            && self.terminal.live.connected
            && !self.terminal.reconnect.suspended
            && !self.actions.palette.is_open()
            && self.terminal.navigating.is_none()
            && crate::actions::catalog_context_available(&self.terminal)
    }

    /// Run a shortcut's command. Returns whether its press stays the app's
    /// until the release. `herdr` is a Herdr prefix style key binding.
    fn run_key_command(
        &mut self,
        command: sheprd_commands::Command,
        herdr: bool,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use sheprd_commands::Command;
        match command {
            Command::Keybinds => {
                if !held
                    && let Err(error) = if herdr {
                        self.toggle_palette_from_prefix(window, cx)
                    } else {
                        self.toggle_palette(window, cx)
                    }
                {
                    self.terminal.live.status = error.to_string();
                }
                true
            }
            command if crate::shell::jump::is_jump(command) => {
                if !held {
                    self.jump_by_key(command, cx);
                }
                window.notify_text_input_changed(&self.terminal_focus);
                true
            }
            Command::Find => {
                if !held {
                    self.open_find(window, cx);
                }
                false
            }
            _ => {
                if !held {
                    // A live update replaces the live status at once, so
                    // the reason stays visible until the next key (L57).
                    let failure = self.run_shortcut(command, herdr, window, cx).err();
                    self.actions.key_status = failure.map(|error| {
                        crate::actions::KeyStatus::new(
                            format!("{}: {error}", command_name(command)),
                            &self.terminal,
                            self.board.selection,
                        )
                    });
                }
                window.notify_text_input_changed(&self.terminal_focus);
                cx.notify();
                true
            }
        }
    }

    /// A Herdr binding is not an iPad ⌘ shortcut. Terminal priority with
    /// Command as Control gives ⌘ keys to the terminal, so the OS menu rows
    /// are unavailable then (native_menus.rs `catalog_rows`); that must not
    /// refuse a Herdr chord, which holds no ⌘ (L57: ctrl+a c swallowed c and
    /// created no tab). The focus requirement still applies.
    fn run_shortcut(
        &mut self,
        command: sheprd_commands::Command,
        herdr: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        if !herdr {
            return self.run_catalog_command(command, None, window.is_window_active(), window, cx);
        }
        if !window.is_window_active() {
            return Err(crate::Error::NativeMenu("inactive terminal focus"));
        }
        self.run_action(command)
    }

    /// The prefix route of `terminal_key_down` for a key without a KeyDown
    /// of its own: the key band's keys and the text UIKit types, from the
    /// software keyboard or through an IME. The caller knows that the key is
    /// for the terminal: a compact window's own row needs no focus. Returns
    /// whether the app took the key; a replayed prefix and every other key
    /// are the caller's to send.
    pub(crate) fn route_generated_key(
        &mut self,
        keystroke: Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.actions.key_status = None;
        let event = KeyDownEvent {
            keystroke,
            is_held: false,
            prefer_character_input: false,
        };
        let route = self.route_host_key(&event, cx);
        let unfocused = !self.terminal_focus.is_focused(window);
        self.actions.host_keys.waits_unfocused(unfocused);
        match route {
            Route::Consume(None) => true,
            Route::Consume(Some(command)) => {
                self.run_key_command(command, true, false, window, cx);
                true
            }
            Route::Native | Route::Terminal => {
                self.copy_for_pc_chord(&event.keystroke, cx)
                    || self.paste_for_control_v(&event.keystroke, cx)
            }
            Route::Replay => false,
        }
    }

    /// A modifier went down or up on the focused terminal. After Ctrl-C
    /// ended a composition, the SDK refuses retirement while Control is
    /// held, and its release is no key up (`terminal_key_up`): the last
    /// modifier's release submits the pending request once more, or the
    /// next typed character would meet the fence.
    pub(crate) fn terminal_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        cx: &mut Context<Self>,
    ) {
        self.link_hover_modifiers(event, cx);
        if !event.modifiers.modified()
            && self.terminal.input.requires_gesture()
            && !self.input_modal()
            && self.find.is_none()
        {
            self.request_text_retirement();
        }
    }

    pub(crate) fn terminal_key_up(
        &mut self,
        event: &KeyUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        crate::p11_observer::callback(
            &self.observation,
            if self.settings_modal {
                "terminal-modal"
            } else {
                "terminal"
            },
            "up",
        );
        self.actions.held_key.up(&event.keystroke.key);
        self.terminal.input.ime_press_ended(&event.keystroke.key);
        if self.end_closing_press(&event.keystroke.key) {
            cx.stop_propagation();
            return;
        }
        // SH1-156: the SDK refuses a retirement request while a key is held
        // (held-press ledger, herdr-uikit PR 16) and admits it again after the
        // release, so a release submits the pending request once more.
        if self.terminal.input.requires_gesture() && !self.input_modal() && self.find.is_none() {
            self.request_text_retirement();
        }
        if self.input_modal() {
            self.actions.consumed.remove(&event.keystroke.key);
            cx.stop_propagation();
            return;
        }
        #[cfg(target_os = "ios")]
        if herdr_uikit::native_edit_action().is_some() {
            cx.stop_propagation();
            return;
        }
        if self.actions.consumed.remove(&event.keystroke.key) {
            cx.stop_propagation();
            return;
        }
        if self.find_handoff.paused {
            cx.stop_propagation();
            return;
        }
        self.refresh_terminal_input();
        if let Some(release) = self.terminal.input.key_up(&event.keystroke.key) {
            self.send_terminal(release);
            cx.stop_propagation();
        }
    }
    pub(crate) fn input_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let options = &self.terminal.input.options;
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_4()
            .text_points(crate::shell::style::text::NAME)
            .child(
                div()
                    .id("option-mode")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if options.option_alt {
                        "Option: Alt"
                    } else {
                        "Option: Native"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The view may still hold a new host's defaults.
                        this.sync_input_settings();
                        this.terminal.input.options.option_alt ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("command-mode")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if options.command_control {
                        "Command: Ctrl"
                    } else {
                        "Command: Local"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The view may still hold a new host's defaults.
                        this.sync_input_settings();
                        this.terminal.input.options.command_control ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("shortcut-priority")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if self.actions.terminal_priority {
                        "Shortcuts: Terminal priority"
                    } else {
                        "Shortcuts: App priority"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.actions.terminal_priority ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("anchor-mode")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if options.caret_anchor {
                        "Candidate: Caret"
                    } else {
                        "Candidate: Clause"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The view may still hold a new host's defaults.
                        this.sync_input_settings();
                        this.terminal.input.options.caret_anchor ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

impl Smoke {
    // Deterministic Simulator adapter exercise; never compiled into device UI.
    pub(crate) fn input_qa_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if std::env::var_os("YEBISU_INPUT_QA").is_some() {
            use gpui::EntityInputHandler;
            return Some(
                div()
                    .flex()
                    .gap_4()
                    .px_4()
                    .child(
                        div()
                            .id("qa-mark")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA mark")
                            .children(crate::qa_ax::mark(crate::qa_ax::ids::BAND_MARK, "QA mark"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.terminal_focus.focus(window, cx);
                                this.replace_and_mark_text_in_range(
                                    None,
                                    "かな😀変換",
                                    Some(2..4),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        div()
                            .id("qa-commit")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA commit")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::BAND_COMMIT,
                                "QA commit",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.replace_text_in_range(None, "かな😀変換", window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("qa-delete")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA delete")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::BAND_DELETE,
                                "QA delete",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let selected =
                                    this.selected_text_range(false, window, cx).map(|s| s.range);
                                this.replace_text_in_range(selected, "", window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("qa-cancel")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA cancel")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::BAND_CANCEL,
                                "QA cancel",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                // UIKit control_input's composing Esc callback.
                                let marked = this.marked_text_range(window, cx);
                                this.replace_text_in_range(marked, "", window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        let _ = cx;
        None
    }
}

#[cfg(test)]
#[path = "terminal_controls_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "keyboard_requests_tests.rs"]
pub(crate) mod keyboard_requests;

fn command_name(command: sheprd_commands::Command) -> String {
    sheprd_commands::COMMANDS
        .iter()
        .find(|info| info.command == command)
        .map_or_else(|| format!("{command:?}"), crate::i18n::command)
}
