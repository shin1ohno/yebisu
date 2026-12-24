//! Presses with modifiers of their own, and the custom keys: a chord or a
//! snippet that a person made in Settings › Key bar. What a custom key does
//! is `yebisu_parity::key_rows::press`; this sends it.
use super::{keys, stroke};
use crate::{app::Smoke, terminal_input::Destination};
use gpui::{Context, Keystroke, Modifiers, Window};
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
                Effect::Enter => self.press_chord("enter", Modifiers::default(), window, cx),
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
