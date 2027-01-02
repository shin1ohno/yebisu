//! Keys that a finger does not have: a row of modifiers that latch and of keys
//! that can be held, the software keyboard put up by hand, and characters typed
//! where the host reports no text field. It keeps the state and says what to
//! send; the app draws the row and sends.

use std::time::{Duration, Instant};

use yebisu_scene_wire::{ClientControl, Mods};

/// Before a held key repeats, and between two repeats.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(60);
/// A longer text is no typing. Each character takes two messages.
const MAX_TYPED: usize = 48;

/// A modifier of the key row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    Shift,
    Ctrl,
    Alt,
    Cmd,
}

/// What a modifier of the row does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Latch {
    #[default]
    Off,
    /// Counts for the next tap or key.
    Armed,
    /// Counts until it is tapped again.
    Locked,
}

/// A key of the row that is down for as long as the finger is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKey {
    Escape,
    Tab,
    Enter,
    Up,
    Down,
    Left,
    Right,
}

impl RowKey {
    /// GPUI's name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Escape => "escape",
            Self::Tab => "tab",
            Self::Enter => "enter",
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// The window that hears the keys. [`Shown::key_window`](crate::Shown::key_window)
/// makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyWindow {
    pub connection: u64,
    pub win: u32,
    /// A text field or a terminal has the keyboard.
    pub accepts_text: bool,
}

/// Whether the software keyboard is up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Keyboard {
    /// While a text field has the keyboard.
    #[default]
    Follows,
    /// The person put it up where there is no text field.
    Up,
    /// The person put it away, until another field gets the keyboard.
    Away,
}

/// The keys of the row, the modifiers of a hardware keyboard and the software
/// keyboard, for one window at a time. What the methods return is to be sent in
/// that order with [`Link::uplink`](crate::Link::uplink).
#[derive(Clone, Debug, Default)]
pub struct Keys {
    window: Option<KeyWindow>,
    keyboard: Keyboard,
    shift: Latch,
    ctrl: Latch,
    alt: Latch,
    cmd: Latch,
    hardware: Mods,
    /// Keys that are down, the last one pressed at the end. Only that one
    /// repeats, at the time beside it.
    held: Vec<RowKey>,
    repeat: Option<Instant>,
}

impl Keys {
    /// Says which window has the keys: the one in
    /// [`front`](crate::Screen::front), or `None` when there is none or the
    /// person leaves the surface. Another window, also the same one on a new
    /// connection, lets go of everything but the modifiers of a hardware
    /// keyboard, which are still down. Call it after every
    /// [`Screen::update`](crate::Screen::update).
    pub fn set_window(&mut self, window: Option<KeyWindow>) -> Vec<ClientControl> {
        let id = |window: KeyWindow| (window.connection, window.win);
        let old = self.window;
        if old.map(id) == window.map(id) {
            let accepts = |window: Option<KeyWindow>| window.is_some_and(|it| it.accepts_text);
            let gained = accepts(window) && !accepts(old);
            if gained && self.keyboard == Keyboard::Away {
                self.keyboard = Keyboard::Follows;
            }
            self.window = window;
            return Vec::new();
        }
        let mut out = Vec::new();
        for key in std::mem::take(&mut self.held) {
            out.extend(self.key_up(key));
        }
        let none = Mods::default();
        if let Some(KeyWindow { win, .. }) = old.filter(|_| self.mods() != none) {
            out.push(ClientControl::Modifiers { win, mods: none });
        }
        // A connection that ended needs no goodbye, and the next one must not
        // hear it.
        if let (Some(old), Some(new)) = (old, window)
            && old.connection != new.connection
        {
            out.clear();
        }
        *self = Self {
            window,
            hardware: self.hardware,
            ..Self::default()
        };
        out.extend(self.announce_since(none));
        out
    }

    /// Whether the software keyboard is to be up: while a text field has the
    /// keyboard, and wherever the person put it up by hand.
    pub fn wants_keyboard(&self) -> bool {
        self.window.is_some_and(|window| match self.keyboard {
            Keyboard::Follows => window.accepts_text,
            Keyboard::Up => true,
            Keyboard::Away => false,
        })
    }

    /// The button that puts the keyboard up and away. Put up by hand it stays
    /// until the person puts it away; put away it stays away until a text field
    /// gets the keyboard anew.
    pub fn tap_keyboard(&mut self) {
        let field = self.accepts_text();
        self.keyboard = match (self.wants_keyboard(), field) {
            (true, true) => Keyboard::Away,
            (false, false) => Keyboard::Up,
            (true, false) | (false, true) => Keyboard::Follows,
        };
    }

    /// The person put it away with a key of the keyboard itself. Do not call
    /// this when the system took it for another reason.
    pub fn keyboard_dismissed(&mut self) {
        if self.wants_keyboard() {
            self.tap_keyboard();
        }
    }

    fn accepts_text(&self) -> bool {
        self.window.is_some_and(|window| window.accepts_text)
    }

    /// Off, armed, locked, and off again.
    pub fn tap_modifier(&mut self, modifier: Modifier) -> Option<ClientControl> {
        let before = self.mods();
        let latch = self.latch_mut(modifier);
        *latch = match *latch {
            Latch::Off => Latch::Armed,
            Latch::Armed => Latch::Locked,
            Latch::Locked => Latch::Off,
        };
        self.announce_since(before)
    }

    /// How to draw a modifier.
    pub fn latch(&self, modifier: Modifier) -> Latch {
        match modifier {
            Modifier::Shift => self.shift,
            Modifier::Ctrl => self.ctrl,
            Modifier::Alt => self.alt,
            Modifier::Cmd => self.cmd,
        }
    }

    fn latch_mut(&mut self, modifier: Modifier) -> &mut Latch {
        match modifier {
            Modifier::Shift => &mut self.shift,
            Modifier::Ctrl => &mut self.ctrl,
            Modifier::Alt => &mut self.alt,
            Modifier::Cmd => &mut self.cmd,
        }
    }

    /// The modifiers that are down on a hardware keyboard. Call it with those
    /// of every hardware event, and with none when the app leaves the screen:
    /// it does not hear of a key that goes up then.
    pub fn set_hardware(&mut self, mods: Mods) -> Option<ClientControl> {
        let before = self.mods();
        self.hardware = mods;
        self.announce_since(before)
    }

    /// For every `press`, `release`, `move`, `scroll` and key message.
    pub fn mods(&self) -> Mods {
        let on = |latch| latch != Latch::Off;
        Mods {
            shift: on(self.shift) || self.hardware.shift,
            ctrl: on(self.ctrl) || self.hardware.ctrl,
            alt: on(self.alt) || self.hardware.alt,
            cmd: on(self.cmd) || self.hardware.cmd,
            function: self.hardware.function,
        }
    }

    /// Call after a `release`, a `long_press` and the `key_up` of a hardware
    /// key: what was armed for them is off again. Scrolling uses nothing up.
    pub fn used(&mut self) -> Option<ClientControl> {
        let before = self.mods();
        let latches = [
            &mut self.shift,
            &mut self.ctrl,
            &mut self.alt,
            &mut self.cmd,
        ];
        for latch in latches {
            if *latch == Latch::Armed {
                *latch = Latch::Off;
            }
        }
        self.announce_since(before)
    }

    /// A finger went down on a key of the row.
    pub fn press(&mut self, key: RowKey, now: Instant) -> Option<ClientControl> {
        if self.held.contains(&key) {
            return None;
        }
        let down = self.key_down(key, false)?;
        self.held.push(key);
        self.repeat = Some(now + REPEAT_AFTER);
        Some(down)
    }

    /// How to draw a key of the row.
    pub fn is_held(&self, key: RowKey) -> bool {
        self.held.contains(&key)
    }

    /// The finger lifted, slid off, or was taken away by the system.
    pub fn lift(&mut self, key: RowKey) -> Vec<ClientControl> {
        let Some(at) = self.held.iter().position(|held| *held == key) else {
            return Vec::new();
        };
        self.held.remove(at);
        if at == self.held.len() {
            // As on a keyboard: the key pressed before it does not take over.
            self.repeat = None;
        }
        let up = self.key_up(key);
        up.into_iter().chain(self.used()).collect()
    }

    /// When [`repeat`](Self::repeat) has something to say.
    pub fn due(&self) -> Option<Instant> {
        self.repeat
    }

    /// The held key once more, if it is time. Repeats that were missed are not
    /// made up for.
    pub fn repeat(&mut self, now: Instant) -> Option<ClientControl> {
        let key = self.held.last().copied()?;
        self.repeat.filter(|due| now >= *due)?;
        self.repeat = Some(now + REPEAT_EVERY);
        self.key_down(key, true)
    }

    /// Text that came without a key press, from the software keyboard or an
    /// input method. As keys when the host reports no text field, so the
    /// shortcuts of a mod work and one that reads keys gets its text, and when
    /// a modifier of the row waits for one character. `None` when it is text
    /// for a field: send it with [`Uplink::commit`](crate::Uplink::commit).
    pub fn typed(&mut self, text: &str) -> Option<Vec<ClientControl>> {
        let mut characters = text.chars();
        let one = characters.next().is_some() && characters.next().is_none();
        let rows = [self.shift, self.ctrl, self.alt, self.cmd];
        let latched = one && rows.iter().any(|latch| *latch != Latch::Off);
        let typing = !self.accepts_text() && text.chars().nth(MAX_TYPED).is_none();
        if !latched && !typing {
            return None;
        }
        let mut out = Vec::new();
        for character in text.chars() {
            out.extend(self.character(character));
        }
        out.extend(self.used());
        Some(out)
    }

    fn character(&self, character: char) -> impl Iterator<Item = ClientControl> + use<> {
        let mut mods = self.mods();
        let plain = !(mods.ctrl || mods.alt || mods.cmd);
        let (key, text) = match character {
            '\n' | '\r' => ("enter".to_owned(), None),
            '\t' => ("tab".to_owned(), None),
            '\u{8}' | '\u{7f}' => ("backspace".to_owned(), None),
            ' ' => ("space".to_owned(), Some(" ".to_owned())),
            _ => {
                let small: String = character.to_lowercase().collect();
                let large = small != character.to_string();
                let text = if mods.shift {
                    character.to_uppercase().collect()
                } else {
                    character.to_string()
                };
                mods.shift |= large;
                (small, Some(text))
            }
        };
        let win = self.window.map(|window| window.win);
        let down = win.map(|win| ClientControl::KeyDown {
            win,
            key: key.clone(),
            // With these held a key types nothing.
            text: text.filter(|_| plain),
            repeat: false,
            mods,
        });
        let up = win.map(|win| ClientControl::KeyUp { win, key, mods });
        down.into_iter().chain(up)
    }

    fn key_down(&self, key: RowKey, repeat: bool) -> Option<ClientControl> {
        let KeyWindow { win, .. } = self.window?;
        Some(ClientControl::KeyDown {
            win,
            key: key.name().to_owned(),
            text: None,
            repeat,
            mods: self.mods(),
        })
    }

    fn key_up(&self, key: RowKey) -> Option<ClientControl> {
        let KeyWindow { win, .. } = self.window?;
        Some(ClientControl::KeyUp {
            win,
            key: key.name().to_owned(),
            mods: self.mods(),
        })
    }

    /// Nothing when the host knows already.
    fn announce_since(&self, before: Mods) -> Option<ClientControl> {
        let KeyWindow { win, .. } = self.window?;
        let mods = self.mods();
        (mods != before).then_some(ClientControl::Modifiers { win, mods })
    }
}
