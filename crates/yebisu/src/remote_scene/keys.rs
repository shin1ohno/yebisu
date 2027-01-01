//! A hardware keyboard, and the keys of the row. While the surface has the
//! focus the host gets every key that reaches it; yebisu keeps no shortcut.
use super::{RemoteSurface, sent};
use gpui::{
    Context, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, ModifiersChangedEvent, Window,
};
use yebisu_scene_client::{Modifier, RowKey};
use yebisu_scene_wire::{ClientControl, Mods};

/// Keys that may be down at once on a hardware keyboard.
const MAX_DOWN: usize = 32;

pub(super) fn mods(modifiers: Modifiers) -> Mods {
    Mods {
        ctrl: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
        cmd: modifiers.platform,
        function: modifiers.function,
    }
}

/// What a key types: its character, in capitals when Shift of the key row is
/// on, and nothing while it is part of a shortcut.
fn typed(key: &Keystroke, mods: Mods) -> Option<String> {
    let text = key.key_char.as_deref()?;
    let types = !text.is_empty() && !text.chars().any(char::is_control);
    if !types || mods.ctrl || mods.cmd {
        return None;
    }
    if mods.shift && !key.modifiers.shift {
        return Some(text.to_uppercase());
    }
    Some(text.to_owned())
}

/// Command-V alone.
fn is_paste(key: &Keystroke) -> bool {
    key.key == "v" && key.modifiers.platform && key.modifiers.number_of_modifiers() == 1
}

/// A dead key or an input source's own key: UIKit makes text of it.
fn is_unfinished(key: &Keystroke) -> bool {
    let one = key.key.chars().count() == 1;
    let shortcut = key.modifiers.control || key.modifiers.platform;
    one && key.key_char.is_none() && !shortcut
}

impl RemoteSurface {
    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asks = self.gate.is_open();
        if self.files_are_shown() || (self.gallery_is_shown() && !asks) {
            // It is for the sheet, or typed into one of its fields.
            return;
        }
        let key = &event.keystroke;
        if self.takes_text() && is_unfinished(key) {
            return;
        }
        // Not handled twice: UIKit would type it as well.
        cx.stop_propagation();
        window.prevent_default();
        if asks {
            self.notice_key(event, window, cx);
            return;
        }
        let said = self.keys.set_hardware(mods(key.modifiers));
        self.say(said);
        if is_paste(key) {
            if !event.is_held {
                self.paste_clipboard(cx);
            }
            return;
        }
        let Some(win) = self.screen.front().map(|shown| shown.window()) else {
            return;
        };
        self.notice.is_pick_answered &= event.is_held;
        let mods = self.keys.mods();
        self.say([ClientControl::KeyDown {
            win,
            key: key.key.clone(),
            text: typed(key, mods),
            repeat: event.is_held,
            mods,
        }]);
        if !self.down.contains(&key.key) && self.down.len() < MAX_DOWN {
            self.down.push(key.key.clone());
        }
        cx.notify();
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let Some(at) = self.down.iter().position(|down| *down == key.key) else {
            return;
        };
        cx.stop_propagation();
        self.down.remove(at);
        if let Some(win) = self.screen.front().map(|shown| shown.window()) {
            self.say([ClientControl::KeyUp {
                win,
                key: key.key.clone(),
                mods: self.keys.mods(),
            }]);
        }
        let used = self.keys.used();
        self.say(used);
        cx.notify();
    }

    pub(super) fn modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self.sheet_is_shown() {
            return;
        }
        let said = self.keys.set_hardware(mods(event.modifiers));
        self.say(said);
    }

    /// Lets go of every key, held on the row or on a hardware keyboard.
    pub(super) fn release_keys(&mut self) {
        let win = self.screen.front().map(|shown| shown.window());
        let mods = self.keys.mods();
        for key in std::mem::take(&mut self.down) {
            self.say(win.map(|win| ClientControl::KeyUp { win, key, mods }));
        }
        for key in super::chrome::HELD {
            let up = self.keys.lift(key);
            self.say(up);
        }
        let said = self.keys.set_hardware(Mods::default());
        self.say(said);
    }

    // The key row.

    pub(super) fn row_key_down(&mut self, key: RowKey, cx: &mut Context<Self>) {
        self.notice.is_pick_answered = false;
        let now = cx.background_executor().now();
        let down = self.keys.press(key, now);
        self.say(down);
        self.watch_repeat(cx);
        cx.notify();
    }

    pub(super) fn row_key_up(&mut self, key: RowKey, cx: &mut Context<Self>) {
        let up = self.keys.lift(key);
        self.say(up);
        self.watch_repeat(cx);
        cx.notify();
    }

    pub(super) fn row_modifier(&mut self, modifier: Modifier, cx: &mut Context<Self>) {
        let said = self.keys.tap_modifier(modifier);
        self.say(said);
        cx.notify();
    }

    /// Repeats a held key of the row for as long as it is held.
    pub(super) fn watch_repeat(&mut self, cx: &mut Context<Self>) {
        self.repeat = self.keys.due().map(|due| {
            let wait = due.saturating_duration_since(cx.background_executor().now());
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(wait).await;
                let _closed = weak.update(cx, |this, cx| {
                    let again = this.keys.repeat(cx.background_executor().now());
                    this.say(again);
                    this.watch_repeat(cx);
                });
            })
        });
    }

    /// The button for the software keyboard.
    pub(super) fn toggle_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.tap_keyboard();
        self.focus.focus(window, cx);
        self.follow_keyboard(window);
        cx.notify();
    }

    /// The iPad's clipboard goes along: the host's own is another one.
    pub(super) fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let (Some(text), Some(front)) = (text, self.screen.front()) {
            sent(front.uplink().paste(front.window(), &text));
        }
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
