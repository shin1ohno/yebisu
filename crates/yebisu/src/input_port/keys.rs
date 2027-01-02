//! Key down, key up and modifiers, from the window's root.
use super::wire;
use crate::app::Smoke;
#[cfg(any(target_os = "ios", test))]
use crate::edit_menu::{EditAction, MenuToken};
use gpui::{Context, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, Window};
use std::time::Duration;
use yebisu_input::{Answer, Mods, Stroke};

/// How long a repeat waits for a release that was missed.
const FRAME: Duration = Duration::from_millis(16);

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
        self.input_port.events += 1;
        if event.is_held {
            self.before_input(window, cx);
        } else {
            let keys = event.keystroke.modifiers;
            self.before_press(!keys.platform && !keys.control, window, cx);
        }
        if self.native_edit(window, cx) {
            return;
        }
        let stroke = wire::stroke(&event.keystroke);
        if event.is_held {
            // Only a key the app has is repeated by herdr-uikit.
            take(window, cx);
            return self.repeat_if_held(stroke, window, cx);
        }
        let card = self.terminal.url_actions.card.is_some();
        // A new key ends an earlier key binding's failure reason (L57).
        self.actions.key_status = None;
        if self.herdr_prefix_context() {
            self.poll_host_keys(cx);
        }
        let (answer, effects) = self.with_core(|core, keys| core.key_down(&stroke, false, keys));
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

    /// herdr-uikit repeats a key by a timer. After a stall that fires before
    /// the release that waits behind it is seen: a letter that was down for
    /// 60 ms was typed three times. So a repeat waits for a frame, and counts
    /// only if nothing else came from the keyboard and the key is still down.
    fn repeat_if_held(&mut self, stroke: Stroke, window: &Window, cx: &mut Context<Self>) {
        let events = self.input_port.events;
        let frame = cx.background_executor().timer(FRAME);
        cx.spawn_in(window, async move |this, cx| {
            frame.await;
            cx.update(|window, cx| {
                this.update(cx, |this, cx| {
                    if this.input_port.events == events {
                        this.repeat_key(&stroke, window, cx);
                    }
                })
            })
            .ok(); // else the window is gone
        })
        .detach();
    }

    fn repeat_key(&mut self, stroke: &Stroke, window: &mut Window, cx: &mut Context<Self>) {
        self.before_input(window, cx);
        if self
            .input_port
            .seen
            .is_some_and(|native| native.keys_down == 0)
        {
            return;
        }
        let (_, effects) = self.with_core(|core, keys| core.key_down(stroke, true, keys));
        self.carry_out(effects, Some(window), cx);
        self.press_over(window, cx);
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
        self.input_port.events += 1;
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
        // The core is not told of the keys that are down: a press that comes
        // together with its modifier is in the count already, and herdr-uikit
        // has not asked yet where it goes (`KeysDown::is_routing`).
        self.sync_input(Some(window), cx);
        if self.terminal_has_keys() {
            self.link_hover_modifiers(event, cx);
        }
    }

    /// A key of the key band or of the keyboard's bar: it goes down and up
    /// at once, where the cursor is.
    pub(crate) fn tap_key(&mut self, stroke: &Stroke, window: &mut Window, cx: &mut Context<Self>) {
        self.before_input(window, cx);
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
        let (_, effects) = self.input_port.core.toggle_latch(mods);
        self.carry_out(effects, Some(window), cx);
        cx.notify();
    }

    /// The app left the foreground: the releases of held keys go elsewhere.
    pub(crate) fn release_held_keys(&mut self, cx: &mut Context<Self>) {
        let effects = self.input_port.core.inactive();
        self.carry_out(effects, None, cx);
    }

    /// Copy, Cut, Paste or Select All from UIKit's own menu or menu bar: the
    /// SDK sends it as a key press. At the terminal it is a command of the
    /// selection; in a field it is the key it looks like.
    #[cfg(any(target_os = "ios", test))]
    fn native_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((action, token)) = self.native_edit_asked() else {
            return false;
        };
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        self.observe_native_edit(action);
        if !self.terminal_has_keys() {
            let edited = self.edit_composition(action, window, cx);
            if edited {
                take(window, cx);
            }
            return edited;
        }
        self.close_url_card(cx);
        self.native_menu_action(action, token, window, cx);
        true
    }
    #[cfg(not(any(target_os = "ios", test)))]
    fn native_edit(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }

    /// The command that the press of this moment stands for, if UIKit made it
    /// of one.
    #[cfg(all(target_os = "ios", not(test)))]
    #[expect(clippy::unused_self, reason = "a test says its own command")]
    fn native_edit_asked(&self) -> Option<(EditAction, Option<MenuToken>)> {
        use herdr_uikit::NativeEditAction;
        let action = match herdr_uikit::native_edit_action()? {
            NativeEditAction::Copy => EditAction::Copy,
            NativeEditAction::Cut => EditAction::Cut,
            NativeEditAction::Paste => EditAction::Paste,
            NativeEditAction::SelectAll => EditAction::SelectAll,
        };
        let token = herdr_uikit::native_edit_menu_token().map(MenuToken::Native);
        Some((action, token))
    }
    #[cfg(test)]
    fn native_edit_asked(&self) -> Option<(EditAction, Option<MenuToken>)> {
        self.input_port.command.map(|action| (action, None))
    }

    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    fn observe_native_edit(&self, action: EditAction) {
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
