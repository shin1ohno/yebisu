//! Presses with modifiers of their own, and the custom keys: a chord or a
//! snippet that a person made in Settings › Key bar. What a custom key does
//! is `yebisu_parity::key_rows::press`; this sends it.
use super::{keys, stroke};
use crate::{app::Smoke, terminal_input::Destination};
use gpui::{Context, KeyDownEvent, Keystroke, Modifiers, Window};
use sheprd_client::protocol::ClientPaneInputEvent;
use yebisu_parity::key_rows::{self, Chord, Effect, Snippet};

impl Smoke {
    /// Presses and releases `key` as a hardware keyboard's press: a chord
    /// with ⌘ runs its shortcut, and a Herdr prefix can take any other.
    /// Returns whether something took it.
    pub(super) fn press_chord(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = Keystroke {
            key: key.into(),
            modifiers,
            key_char: None,
        };
        if modifiers.platform {
            self.dispatch_chord(keystroke, window, cx);
            return true;
        }
        if (modifiers.modified() || self.actions.host_keys.armed())
            && self.route_generated_key(keystroke, window, cx)
        {
            return true;
        }
        self.send_chord(key, modifiers)
    }

    /// The host's Herdr prefix, as a hardware press of it. A terminal without
    /// the focus hears no such press, so the key goes there by itself.
    /// Neither does one with Control go through the focus: a Control-J there
    /// can be the input method's.
    pub(super) fn press_prefix(
        &mut self,
        prefix: Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_focus.is_focused(window) && !prefix.modifiers.control {
            self.dispatch_chord(prefix, window, cx);
        } else if !self.route_generated_key(prefix.clone(), window, cx) {
            self.send_chord(&prefix.key, prefix.modifiers);
        }
    }

    /// Sends a press and a release of `key` to the terminal, whatever a
    /// shortcut or a prefix would make of it.
    fn send_chord(&mut self, key: &str, modifiers: Modifiers) -> bool {
        let report_all = self.terminal.input.report_all;
        let press = stroke(key, modifiers);
        let Some(press) = self.terminal.input.chord_down(&press, report_all) else {
            return false;
        };
        self.handoff.resume_typing();
        let sent = self.send_terminal(press);
        if let Some(release) = self.terminal.input.key_up(key) {
            self.send_terminal(release);
        }
        sent
    }

    /// The software keyboard's Return, Delete and Tab arrive as key presses
    /// and not as text (herdr-uikit `insert_control`): one of them takes the
    /// latch as a typed letter does. Returns whether it was pressed here.
    pub(crate) fn press_latched_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        if event.is_held
            || event.keystroke.modifiers.modified()
            || !matches!(key, "enter" | "backspace" | "tab")
            || !self.key_band_can_apply(window)
            || self.terminal.input.composition.marked.is_some()
        {
            return false;
        }
        self.refresh_terminal_input();
        self.sync_handoff();
        let Some(destination) = self.terminal.input.destination.clone() else {
            return false;
        };
        let modifiers = self.shell.frame.key_band.take(&destination);
        if !modifiers.modified() {
            return false;
        }
        self.press_chord(key, modifiers, window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
        true
    }

    /// Does what the custom key `id` does, in order. A step that was refused
    /// ends the press: Return after a snippet that did not arrive would run
    /// whatever else is on the line.
    pub(super) fn press_custom_key(
        &mut self,
        id: u32,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let latch = keys::mods(self.shell.frame.key_band.latched(&destination));
        let composing = self.terminal.input.composition.marked.is_some();
        let press = key_rows::press(&self.shell.frame.key_rows, id, latch, composing);
        self.shell
            .frame
            .key_band
            .set(keys::modifiers(press.latch), destination);
        for effect in press.effects {
            let taken = match effect {
                Effect::Key(chord) | Effect::CommandChord(chord) => {
                    self.press_own_chord(&chord, window, cx)
                }
                Effect::Commit(text) => self.type_snippet(&text, window, cx),
                Effect::Paste(text) => self.paste_snippet(&text),
                Effect::Enter => {
                    // Codex would take the Return as a part of the text (issue 491).
                    if self.compose_reader().key_first() {
                        self.press_chord("right", Modifiers::default(), window, cx);
                    }
                    self.press_chord("enter", Modifiers::default(), window, cx)
                }
                // What only a built-in key does (`press_key_band`).
                Effect::Prefix
                | Effect::SystemPaste
                | Effect::Hide
                | Effect::Compose
                | Effect::EditKeys => false,
            };
            if !taken {
                break;
            }
        }
    }

    fn press_own_chord(
        &mut self,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.press_chord(chord.key(), keys::modifiers(chord.mods()), window, cx)
    }

    /// Types a snippet as the software keyboard would, so one character can
    /// complete a Herdr prefix.
    fn type_snippet(
        &mut self,
        text: &Snippet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.terminal.input.fresh_press();
        let Some(input) = self.terminal.input.commit(text.as_str()) else {
            return false;
        };
        self.handoff.resume_typing();
        self.route_typed(&input, false, window, cx) || self.send_terminal(input)
    }

    /// Line breaks go as one paste, so that a shell does not run each line.
    fn paste_snippet(&mut self, text: &Snippet) -> bool {
        self.terminal.input.fresh_press();
        let Some(mut input) = self.terminal.input.commit(text.as_str()) else {
            return false;
        };
        input.event = ClientPaneInputEvent::Paste(text.as_str().to_owned());
        self.actions.host_keys.clear_press();
        self.handoff.resume_typing();
        self.send_terminal(input)
    }
}
