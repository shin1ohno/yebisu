//! Keys: where each came from and what became of it.
//!
//! A key is recorded once, when its fate is known, and before anything it
//! causes: `with` keeps later events waiting while [`State::key`] is set. The
//! fate comes from the place that decided it ([`queued`], [`command`],
//! [`declined`]); a key nobody claimed is settled when GPUI is done with it.
use super::{
    State,
    privacy::{Whose, may_record},
    state as facts, with,
};
use crate::app::Smoke;
use gpui::{
    App, KeyDownEvent, KeyUpEvent, Keystroke, KeystrokeEvent, ModifiersChangedEvent,
    OperatingSystem, Window,
};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};
use std::collections::BTreeMap;
use yebisu_check::event::{Event, Field, KeyPhase, Origin, Outcome};

/// A Command key held longer than this may be one whose release was lost.
#[cfg(target_os = "ios")]
const FRESH: std::time::Duration = std::time::Duration::from_secs(2);

/// What the SDK knows about presses while it delivers a `KeyDown`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Press {
    /// Presses with a key in the window's ledger now, modifiers included.
    pub(super) keyed: u8,
    /// The same before this key.
    pub(super) before: u8,
    /// UIKit's Copy, Cut, Paste or Select All made the key.
    pub(super) native_edit: bool,
    /// The key carries Command, which only a chord does.
    pub(super) chord: bool,
    /// The oldest press began less than two seconds ago (`FRESH`).
    pub(super) fresh: bool,
    /// The key state knows a key that no view saw pressed.
    pub(super) key_state_only: bool,
}

/// `Hardware` only on the evidence of a press (the table in `recorder`).
pub(super) fn origin(press: Press) -> Origin {
    let command_held = (press.native_edit || press.chord) && press.keyed > 0 && press.fresh;
    if press.keyed > press.before || command_held {
        Origin::Hardware
    } else if press.native_edit || press.chord || press.key_state_only {
        Origin::Menu
    } else {
        Origin::Software
    }
}

/// Keys seen down, and the ledger's count between keys.
#[derive(Default)]
pub(super) struct Held {
    down: BTreeMap<String, Down>,
    presses: u8,
    /// Who makes the next key: yebisu's own bar replays a chord as a key.
    next: Option<Origin>,
    /// The fate of a key an earlier observer of the same key press decided.
    early: Option<Outcome>,
    /// The key of the wire event on its way to the queue.
    wire: Option<Wire>,
    serial: u64,
}

struct Down {
    chord: String,
    origin: Origin,
    recorded: bool,
    /// UIKit got the press after yebisu, so it gets the release too.
    passed: bool,
}

/// A key whose fate is not known yet.
pub(super) struct Pressed {
    phase: KeyPhase,
    name: String,
    chord: String,
    origin: Origin,
    recorded: bool,
    /// UIKit types it when yebisu leaves it alone.
    types: bool,
    /// What it means when nobody says.
    unclaimed: Outcome,
    serial: u64,
    /// GPUI dispatches it, so its release comes too.
    dispatched: bool,
    /// Who pressed the same key, which was not released since.
    began: Option<Origin>,
    /// Its usage and characters, as UIKit has them.
    press: Option<(u16, String)>,
    /// [`down`] heard whether it repeats. An interceptor that takes the key
    /// keeps it from there; then a key that is still down repeats.
    heard: bool,
}

enum Wire {
    Key {
        phase: KeyPhase,
        keystroke: Keystroke,
    },
    Text,
    Other,
}

fn chord(keystroke: &Keystroke) -> String {
    keystroke.unparse(OperatingSystem::Ios)
}

/// The text a key types by itself. A chord types none, and named keys (Return,
/// arrows) are no text.
fn typed_text(keystroke: &Keystroke) -> Option<&str> {
    let modifiers = keystroke.modifiers;
    if modifiers.control || modifiers.platform || modifiers.function {
        return None;
    }
    match keystroke.key.as_str() {
        "space" => Some(" "),
        key if key.chars().count() == 1 => Some(key),
        _ => None,
    }
}

fn reason(why: &str) -> Outcome {
    Outcome::Dropped(why.into())
}

impl State {
    /// Whether the record may name a key: always when it types nothing.
    fn may_type(&self, keystroke: &Keystroke) -> bool {
        let Some(text) = typed_text(keystroke) else {
            return true;
        };
        let saved = self.saved.as_deref();
        match self.field {
            // One letter of an address cannot be told from one the session
            // asked for, so only a key that names no host is recorded.
            field @ (Field::HostForm | Field::SettingsFile) => {
                may_record(field, &self.target, text, &[], saved)
            }
            // The field holds the letter already when its release comes.
            field => {
                self.may(field, &self.held) && self.may(field, &format!("{}{text}", self.held))
            }
        }
    }

    fn press(&mut self, phase: KeyPhase, keystroke: &Keystroke, origin: Origin) -> u64 {
        // A key inside a key (a replayed chord) ends the wait of the outer one.
        self.settle_key(None);
        self.keys.serial = self.keys.serial.wrapping_add(1);
        let text = typed_text(keystroke);
        let own_field = !matches!(self.field, Field::Terminal | Field::Nowhere);
        self.key = Some(Pressed {
            phase,
            name: keystroke.key.clone(),
            chord: chord(keystroke),
            origin,
            recorded: self.may_type(keystroke),
            types: text.is_some(),
            unclaimed: if own_field {
                Outcome::Field
            } else {
                Outcome::Swallowed
            },
            serial: self.keys.serial,
            dispatched: false,
            began: None,
            press: self.pressed_as(phase, &keystroke.key),
            heard: false,
        });
        self.keys.serial
    }

    /// Records the running key with its fate, then what waited for it.
    /// `None` is a key nobody claimed.
    pub(super) fn settle_key(&mut self, outcome: Option<Outcome>) {
        let Some(mut key) = self.key.take() else {
            return;
        };
        let outcome = outcome.unwrap_or(key.unclaimed);
        if let Some(began) = key.began.filter(|_| !key.heard) {
            key.phase = KeyPhase::Repeat;
            key.origin = began;
        }
        if key.origin == Origin::KeyBar {
            // The latch of the bar's own key is spent with it.
            self.keys.next = None;
        }
        if key.dispatched {
            self.keys.down.insert(
                key.name,
                Down {
                    chord: key.chord.clone(),
                    origin: key.origin,
                    recorded: key.recorded,
                    passed: outcome == Outcome::InputMethod,
                },
            );
        }
        if key.recorded {
            // Only a press has them: a key that the app sends has none of its own.
            let press = key.press.filter(|_| key.origin == Origin::Hardware);
            let (usage, characters) = press.unzip();
            self.emit(Event::Key {
                phase: key.phase,
                chord: key.chord,
                origin: key.origin,
                outcome,
                characters,
                usage,
            });
        }
        self.release_waiting();
    }

    /// The running key is known, or was none: what waited for it follows.
    fn release_waiting(&mut self) {
        for event in std::mem::take(&mut self.waiting) {
            self.emit(event);
        }
    }

    /// The bar's latch is spent with the commit it was meant for.
    pub(super) fn forget_latch(&mut self) {
        self.keys.next = None;
    }

    pub(super) fn sample_presses(&mut self, window: gpui::AnyWindowHandle) {
        if let Some(press) = sdk::press(window) {
            self.keys.presses = press.keyed;
        }
        self.keys.early = None;
    }
}

/// A modifier went down or up, which the ledger knows already. A quick hand
/// presses the next key before the next poll, and that press must not look as
/// if the ledger had not grown.
pub(super) fn modifiers(event: &ModifiersChangedEvent, window: &Window) {
    let press = sdk::press(window.window_handle());
    with(|state| {
        let origin = match press {
            _ if BY_THE_APP.get() => Origin::Synthetic,
            None => Origin::Synthetic,
            // The last one that goes up leaves an empty ledger behind.
            Some(press) if press.keyed.max(state.keys.presses) > 0 => Origin::Hardware,
            // GPUI learned by itself that none is held, as after another app.
            Some(_) => Origin::Software,
        };
        if let Some(press) = press {
            state.keys.presses = press.keyed;
        }
        state.emit(Event::Modifiers {
            ctrl: event.modifiers.control,
            alt: event.modifiers.alt,
            shift: event.modifiers.shift,
            cmd: event.modifiers.platform,
            origin: Some(origin),
        });
    });
}

thread_local! {
    /// The session itself sends a key.
    static BY_THE_APP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Keys that `send` sends are nobody's: the ledger of the SDK does not tell them
/// from the software keyboard's.
pub(crate) fn by_the_app(send: impl FnOnce()) {
    BY_THE_APP.set(true);
    send();
    BY_THE_APP.set(false);
}

/// Whether the session itself sends what comes in now.
pub(super) fn by_the_app_now() -> bool {
    BY_THE_APP.get()
}

/// Whose the key is now: the app may have changed since its last frame.
fn aim(window: &Window, cx: &App) {
    if let Some(Some(app)) = window.root::<Smoke>() {
        facts::aim(app.read(cx), window);
    }
}

/// GPUI starts to dispatch a `KeyDown`, before any binding or handler.
pub(super) fn intercepted(event: &KeystrokeEvent, window: &Window, cx: &mut App) {
    let keystroke = &event.keystroke;
    if keystroke.is_modifier_key() {
        return; // GPUI's report of a modifier released alone, not a KeyDown.
    }
    aim(window, cx);
    let window = window.window_handle();
    let press = sdk::press(window);
    let serial = with(|state| {
        // Only a press adds to the ledger, a repeat never does: a key still
        // down here is then one whose release was lost.
        let anew = press.is_some_and(|press| press.keyed > state.keys.presses);
        let origin = match (state.keys.next.take(), press) {
            _ if BY_THE_APP.get() => Origin::Synthetic,
            (Some(origin), _) => origin,
            (None, Some(press)) => origin(Press {
                before: state.keys.presses,
                chord: keystroke.modifiers.platform,
                ..press
            }),
            (None, None) => Origin::Synthetic,
        };
        let early = state.keys.early.take();
        let down = state.keys.down.get(&keystroke.key).filter(|_| !anew);
        let began = down.map(|down| down.origin);
        let serial = state.press(KeyPhase::Down, keystroke, origin);
        if let Some(key) = &mut state.key {
            key.dispatched = true;
            key.began = began;
        }
        if early.is_some() {
            state.settle_key(early);
        }
        serial
    });
    finish_later(serial, window, cx);
}

/// Settles the key once GPUI has offered it to everyone: the end of the update
/// UIKit's callback runs in, before UIKit types the key itself.
fn finish_later(serial: Option<u64>, window: gpui::AnyWindowHandle, cx: &mut App) {
    let Some(serial) = serial else { return };
    cx.defer(move |_| {
        with(|state| {
            if state.key.as_ref().is_some_and(|key| key.serial == serial) {
                state.settle_key(None);
            }
            state.sample_presses(window);
        });
    });
}

/// The same `KeyDown` on its way to the focused element: whether it repeats.
/// A repeat belongs to the press that began it, which added to the ledger.
pub(super) fn down(event: &KeyDownEvent) {
    with(|state| {
        if let Some(key) = &mut state.key {
            key.heard = true;
            if event.is_held {
                key.phase = KeyPhase::Repeat;
                key.origin = key.began.unwrap_or(key.origin);
            }
        }
    });
}

/// A `KeyUp` on its way to the focused element. Its chord is the one that was
/// pressed: a hand may let go of Control before the letter.
pub(super) fn up(event: &KeyUpEvent, window: &Window, cx: &mut App) {
    aim(window, cx);
    let window = window.window_handle();
    let press = sdk::press(window);
    let serial = with(|state| {
        let down = state.keys.down.remove(&event.keystroke.key);
        // Made keys come down and up in one call, so a release alone is a
        // press UIKit kept for its input method, or one that began elsewhere.
        let origin = match (&down, press) {
            _ if BY_THE_APP.get() => Origin::Synthetic,
            (Some(down), _) => down.origin,
            (None, Some(_)) => Origin::Hardware,
            (None, None) => Origin::Synthetic,
        };
        let serial = state.press(KeyPhase::Up, &event.keystroke, origin);
        if let (Some(key), Some(down)) = (&mut state.key, &down) {
            key.chord.clone_from(&down.chord);
            key.recorded = down.recorded;
        }
        if down.is_none_or(|down| down.passed)
            && let Some(key) = &mut state.key
        {
            key.unclaimed = Outcome::InputMethod;
        }
        serial
    });
    finish_later(serial, window, cx);
}

/// GPUI found nobody for the key, or a binding for it. An unclaimed one goes
/// to UIKit, which types it only while its text view is first responder.
pub(super) fn resolved(event: &KeystrokeEvent) {
    if event.keystroke.is_modifier_key() {
        return;
    }
    with(|state| {
        let Some(key) = &state.key else { return };
        let outcome = match &event.action {
            Some(action) => Outcome::Command(action.name().into()),
            None => match state.last.gate {
                Some(gate) if key.types && state.field == Field::Terminal && !gate.takes_text() => {
                    reason(gate.code())
                }
                _ => Outcome::InputMethod,
            },
        };
        state.settle_key(Some(outcome));
    });
}

/// Someone decided what becomes of the running key.
fn outcome(outcome: Outcome) {
    with(|state| {
        if state.key.is_some() {
            state.settle_key(Some(outcome));
        } else {
            state.keys.early = Some(outcome);
        }
    });
}

/// The running key runs the yebisu command `name`. Recorded before the command
/// runs, so what it causes on a host comes after it. A command that then
/// refuses is recorded as such ([`refused`]).
pub(crate) fn command(name: &str) {
    outcome(Outcome::Command(name.into()));
}

/// `terminal_key_down` offered the key to the terminal's input, which made
/// nothing of it.
pub(crate) fn declined(input: &crate::terminal_input::TerminalInput) {
    let why = if input.held_until_tap().is_some() {
        reason(crate::terminal_input::KeyDrop::HeldForTap.code())
    } else if input.destination.is_none() {
        reason(crate::terminal_input::KeyDrop::NoDestination.code())
    } else if !input.composition.text.is_empty() {
        Outcome::InputMethod
    } else {
        return; // Text for UIKit to type, or a chord the terminal has no key for.
    };
    with(|state| state.settle_key(Some(why)));
}

/// The name of a command in Herdr's catalog.
fn command_name(command: sheprd_commands::Command) -> Option<&'static str> {
    sheprd_commands::COMMANDS
        .iter()
        .find(|info| info.command == command)
        .map(|info| info.name)
}

/// Whether `command`, which a key just ran, did nothing but say why.
pub(crate) fn refused(command: sheprd_commands::Command, refused: bool) {
    if let Some(name) = command_name(command).filter(|_| refused) {
        menu_refused(name);
    }
}

/// The same for a command picked in the menu bar. A fact named
/// `refused_command`, recorded every time.
pub(crate) fn menu_refused(name: &str) {
    with(|state| {
        state.emit(Event::Screen {
            key: "refused_command".into(),
            value: name.into(),
        });
    });
}

/// The running key runs `command`; a repeat of it does nothing more.
pub(crate) fn key_command(command: sheprd_commands::Command, held: bool) {
    outcome(match command_name(command) {
        Some(name) if !held => Outcome::Command(name.into()),
        _ => Outcome::Swallowed,
    });
}

/// The Herdr prefix route took the key: it armed the prefix, or ended it
/// without a command.
pub(crate) fn prefix_key(armed: bool) {
    outcome(if armed {
        Outcome::Command("prefix".into())
    } else {
        Outcome::Swallowed
    });
}

/// Command-C or Command-V on the terminal.
pub(crate) fn edit_key(keystroke: &Keystroke) {
    let modifiers = keystroke.modifiers;
    command(
        match (keystroke.key.as_str(), modifiers.alt, modifiers.shift) {
            ("c", true, _) => "copy_as_one_line",
            ("c", false, _) => "copy",
            (_, _, true) => "paste_image",
            _ => "paste",
        },
    );
}

/// UIKit's Copy, Cut, Paste or Select All reached yebisu as a key.
pub(crate) fn native_edit(action: crate::edit_menu::EditAction, allowed: bool) {
    outcome(if allowed {
        Outcome::Command(action.entry().into())
    } else {
        reason("edit_unavailable")
    });
}

/// A command picked in the menu bar. Its items register no shortcut, so no
/// key belongs to it.
pub(crate) fn menu_command(name: &str) {
    with(|state| {
        state.settle_key(None);
        state.emit(Event::Key {
            phase: KeyPhase::Down,
            chord: "menu".into(),
            origin: Origin::Menu,
            outcome: Outcome::Command(name.into()),
            characters: None,
            usage: None,
        });
    });
}

/// A tap on one of yebisu's own keys. One nothing came of is settled when the
/// next frame begins.
pub(crate) fn band_key(whose: Whose<'_>, keystroke: &Keystroke) {
    with(|state| {
        state.aim(&whose);
        state.press(KeyPhase::Down, keystroke, Origin::KeyBar);
    });
}

/// The bar's Command latch turns the text into a chord, which GPUI dispatches
/// as a key of its own.
pub(crate) fn commit_became_key() {
    with(|state| {
        state.edit_became_key();
        state.key = None;
        state.release_waiting();
    });
}

/// The bar lets its key go in the same tap.
pub(crate) fn released(keystroke: &Keystroke) {
    with(|state| state.press(KeyPhase::Up, keystroke, Origin::KeyBar));
}

/// The next key is made with the bar's latch (`on`): a chord the bar replays
/// through GPUI, or a letter typed under it.
pub(crate) fn latched(on: bool) {
    with(|state| state.keys.next = on.then_some(Origin::KeyBar));
}

/// A commit yebisu takes as a key: after a Herdr prefix, under the bar's
/// latch, or a control character.
pub(crate) fn typed_key(keystroke: &Keystroke) {
    with(|state| {
        if state.key.is_some() {
            return; // A tap on the bar already is this key.
        }
        state.edit_became_key();
        let origin = state.keys.next.take().unwrap_or(Origin::Software);
        state.press(KeyPhase::Down, keystroke, origin);
    });
}

/// An event on its way to the terminal's queue.
pub(crate) fn sending(event: &ClientPaneInputEvent) {
    with(|state| {
        state.keys.wire = Some(match event {
            ClientPaneInputEvent::Key {
                code,
                modifiers,
                kind,
                ..
            } => Wire::Key {
                phase: match kind {
                    ClientKeyKind::Press => KeyPhase::Down,
                    ClientKeyKind::Repeat => KeyPhase::Repeat,
                    ClientKeyKind::Release => KeyPhase::Up,
                },
                keystroke: wire_keystroke(code, *modifiers),
            },
            ClientPaneInputEvent::TextCommit(_) => Wire::Text,
            ClientPaneInputEvent::Mouse { .. } | ClientPaneInputEvent::Paste(_) => Wire::Other,
        });
    });
}

/// What `send_terminal` did with the event of [`sending`]: `None` when the
/// queue took it, else why not. Called before the queue is flushed, so a host
/// cannot answer first.
pub(crate) fn queued(refused: Option<&str>) {
    with(|state| {
        let outcome = refused.map_or(Outcome::Terminal, reason);
        match state.keys.wire.take() {
            Some(Wire::Key { .. }) if state.key.is_some() => state.settle_key(Some(outcome)),
            // The band's latch turned the committed letter into this key.
            Some(Wire::Key { phase, keystroke }) if state.editing() => {
                state.edit_became_key();
                if state.may_type(&keystroke) {
                    state.emit(Event::Key {
                        phase,
                        chord: chord(&keystroke),
                        origin: Origin::KeyBar,
                        outcome,
                        characters: None,
                        usage: None,
                    });
                }
            }
            Some(Wire::Text) if state.key.is_some() => state.settle_key(Some(outcome)),
            Some(Wire::Text) => state.commit_sent(refused.is_none()),
            _ => {}
        }
    });
}

/// A wire key as GPUI would have pressed it.
fn wire_keystroke(code: &ClientKeyCode, modifiers: u8) -> Keystroke {
    use ClientKeyCode as Code;
    let key = match code {
        Code::Backspace => "backspace".into(),
        Code::Enter => "enter".into(),
        Code::Left => "left".into(),
        Code::Right => "right".into(),
        Code::Up => "up".into(),
        Code::Down => "down".into(),
        Code::Home => "home".into(),
        Code::End => "end".into(),
        Code::PageUp => "pageup".into(),
        Code::PageDown => "pagedown".into(),
        Code::Tab | Code::BackTab => "tab".into(),
        Code::Delete => "delete".into(),
        Code::Insert => "insert".into(),
        Code::Esc => "escape".into(),
        Code::Char(' ') | Code::Null => "space".into(),
        Code::Char(c) => c.to_string(),
        Code::F(n) => format!("f{n}"),
    };
    Keystroke {
        key,
        modifiers: gpui::Modifiers {
            shift: modifiers & 1 != 0,
            control: modifiers & 2 != 0,
            alt: modifiers & 4 != 0,
            ..gpui::Modifiers::default()
        },
        key_char: None,
    }
}

/// The SDK's press ledger; `None` off iOS, where a test makes the keys.
mod sdk {
    use super::Press;

    #[cfg(target_os = "ios")]
    pub(super) fn press(window: gpui::AnyWindowHandle) -> Option<Press> {
        // Without a ledger nothing proves a press: software, not hardware.
        let hold = herdr_uikit::native_hardware_hold(window).unwrap_or_default();
        Some(Press {
            keyed: hold.keyed,
            before: 0,
            native_edit: herdr_uikit::native_edit_action().is_some(),
            chord: false,
            fresh: hold.oldest.is_some_and(|held| held <= super::FRESH),
            key_state_only: hold.key_state_only,
        })
    }

    #[cfg(not(target_os = "ios"))]
    pub(super) fn press(_: gpui::AnyWindowHandle) -> Option<Press> {
        #[cfg(test)]
        return super::pretend::get();
        #[cfg(not(test))]
        None
    }
}

/// Host tests stand in for the SDK's ledger.
#[cfg(test)]
pub(crate) mod pretend {
    use super::Press;
    use std::cell::Cell;

    thread_local! {
        static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
        static IPAD: Cell<bool> = const { Cell::new(false) };
    }

    #[cfg(not(target_os = "ios"))]
    pub(super) fn get() -> Option<Press> {
        PRESS.get()
    }

    pub(in super::super) fn set(press: Option<Press>) {
        PRESS.set(press);
    }

    /// A scripted hand on a made iPad: the ledger holds `keyed` presses, and
    /// what touches the screen is a finger. `None` takes the iPad away: then
    /// nothing says that the input is a hand's.
    pub(crate) fn ipad(keyed: Option<u8>) {
        PRESS.set(keyed.map(|keyed| Press {
            keyed,
            fresh: true,
            ..Press::default()
        }));
        IPAD.set(keyed.is_some());
    }

    /// UIKit makes the next key of its own Copy or Paste.
    #[cfg(not(target_os = "ios"))]
    pub(crate) fn native_edit(made: bool) {
        let press = PRESS.get();
        PRESS.set(press.map(|press| Press {
            native_edit: made,
            ..press
        }));
    }

    pub(in super::super) fn has_ipad() -> bool {
        IPAD.get()
    }
}
