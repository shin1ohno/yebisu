//! Key down, key up and modifiers, from the window's root.
use super::wire;
use crate::app::Smoke;
use gpui::{Context, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, Window};
use yebisu_input::{Answer, Mods, Stroke};

/// The app has the event: UIKit does not get it.
fn take(window: &mut Window, cx: &mut Context<Smoke>) {
    cx.stop_propagation();
    window.prevent_default();
}

impl Smoke {
    pub(crate) fn input_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        self.observe_key("down");
        if event.keystroke.key.is_empty() {
            // A key GPUI has no name for: it is nobody's here.
            return;
        }
        self.before_input(window, cx);
        if self.input_port.foreign {
            // TEMPORARY (`foreign`): only the shortcuts of every surface.
            if let Some(command) = self.shortcut_everywhere(&event.keystroke) {
                if !event.is_held {
                    self.run_shortcut_everywhere(command, window, cx);
                }
                take(window, cx);
            }
            return;
        }
        if self.native_edit(event, window, cx) {
            return;
        }
        if event.is_held && self.zoom_repeats(&event.keystroke, cx) {
            take(window, cx);
            return;
        }
        let card = self.terminal.url_actions.card.is_some() && !event.is_held;
        if !event.is_held {
            // A new key ends an earlier key binding's failure reason (L57).
            self.actions.key_status = None;
            if self.herdr_prefix_context() {
                self.poll_host_keys(cx);
            }
        }
        let stroke = wire::stroke(&event.keystroke);
        let held = event.is_held;
        let (answer, effects) = self.with_core(|core, keys| core.key_down(&stroke, held, keys));
        self.carry_out(effects, Some(window), cx);
        self.press_over(window, cx);
        if card {
            // Any key closes a link card; Escape does nothing else.
            self.close_url_card(cx);
        }
        if answer == Answer::Taken {
            take(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn input_key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        self.observe_key("up");
        self.before_input(window, cx);
        let effects = self.input_port.core.key_up(&event.keystroke.key);
        self.carry_out(effects, Some(window), cx);
    }

    pub(crate) fn input_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.before_input(window, cx);
        // On a Mac a Control chord comes behind the text typed before it.
        let control = event.modifiers.control;
        if control && !std::mem::replace(&mut self.input_port.control, control) {
            self.input_port.core.control_down();
        }
        self.input_port.control = control;
        if self.terminal_has_keys() {
            self.link_hover_modifiers(event, cx);
        }
    }

    /// A key of the key band or of the keyboard's bar: it goes down and up
    /// at once, where the cursor is.
    pub(crate) fn tap_key(&mut self, stroke: &Stroke, window: &mut Window, cx: &mut Context<Self>) {
        self.before_input(window, cx);
        if self.input_port.foreign {
            return;
        }
        let effects = self.with_core(|core, keys| core.tap(stroke, keys));
        self.carry_out(effects, Some(window), cx);
        cx.notify();
    }

    /// Latches a modifier of the key band for the next key at the terminal.
    pub(crate) fn latch_modifier(
        &mut self,
        mods: Mods,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.before_input(window, cx);
        self.input_port.core.toggle_latch(mods);
        cx.notify();
    }

    /// The app left the foreground: the releases of held keys go elsewhere.
    pub(crate) fn release_held_keys(&mut self, cx: &mut Context<Self>) {
        let effects = self.input_port.core.inactive();
        self.carry_out(effects, None, cx);
    }

    fn run_shortcut_everywhere(
        &mut self,
        command: super::keymap::AppCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.input_port.core.place().kind();
        self.carry_out(
            vec![yebisu_input::Effect::Run(command, at)],
            Some(window),
            cx,
        );
    }

    /// Copy, Cut, Paste or Select All from UIKit's own menu or menu bar: the
    /// SDK sends it as a key press. At the terminal it is a command of the
    /// selection; in a field it is the key it looks like.
    #[cfg(target_os = "ios")]
    fn native_edit(
        &mut self,
        _: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::edit_menu::{EditAction, MenuToken};
        use herdr_uikit::NativeEditAction;
        let Some(action) = herdr_uikit::native_edit_action() else {
            return false;
        };
        #[cfg(target_abi = "sim")]
        self.observe_native_edit(action);
        if !self.terminal_has_keys() {
            return false;
        }
        self.close_url_card(cx);
        let token = herdr_uikit::native_edit_menu_token().map(MenuToken::Native);
        let action = match action {
            NativeEditAction::Copy => EditAction::Copy,
            NativeEditAction::Cut => EditAction::Cut,
            NativeEditAction::Paste => EditAction::Paste,
            NativeEditAction::SelectAll => EditAction::SelectAll,
        };
        self.native_menu_action(action, token, window, cx);
        true
    }
    #[cfg(not(target_os = "ios"))]
    fn native_edit(&mut self, _: &KeyDownEvent, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }

    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    fn observe_native_edit(&self, action: herdr_uikit::NativeEditAction) {
        let covered = self.top_surface().is_some();
        if std::env::var_os("YEBISU_NATIVE_QA").is_some() {
            self.observation.record(serde_json::json!({
                "kind": "native-consumer", "action": format!("{action:?}"), "modal": self.settings_modal
            }));
        }
        if covered && std::env::var_os("YEBISU_P11_QA").is_some() {
            self.observation.record(
                serde_json::json!({"kind": "p11-native-blocked", "action": format!("{action:?}")}),
            );
        }
    }

    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    fn observe_key(&self, edge: &'static str) {
        let owner = if self.settings_modal {
            "sheet-modal"
        } else {
            "terminal"
        };
        crate::p11_observer::callback(&self.observation, owner, edge);
    }
}
