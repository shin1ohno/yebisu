//! One key with modifiers, as a person or a file spells it.
//!
//! `Chord::parse` accepts the spellings of the app's `parse_key`
//! (`actions/herdr_keys.rs`), so a chord from a Herdr config reads the same
//! here. Key names are GPUI's: `pageup`, `escape`, `a`.

use crate::{Error, Result};

/// What an error calls a chord.
const CHORD: &str = "the key chord";
/// The most bytes of a spelling; every sensible one is far shorter.
const SPELLING_BYTES: usize = 256;

/// Keys with a glyph or a name of their own: name, label, spoken name.
const NAMED: [(&str, &str, &str); 15] = [
    ("backspace", "⌫", "Delete"),
    ("delete", "⌦", "Forward Delete"),
    ("down", "↓", "Down arrow"),
    ("end", "End", "End"),
    ("enter", "↩", "Return"),
    ("escape", "⎋", "Escape"),
    ("home", "Home", "Home"),
    ("insert", "Ins", "Insert"),
    ("left", "←", "Left arrow"),
    ("pagedown", "PgDn", "Page Down"),
    ("pageup", "PgUp", "Page Up"),
    ("right", "→", "Right arrow"),
    ("space", "␣", "Space"),
    ("tab", "⇥", "Tab"),
    ("up", "↑", "Up arrow"),
];

/// The modifiers of a chord or of the bar's latch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    /// Control.
    pub ctrl: bool,
    /// Alt, which the iPad calls Option.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Command, GPUI's platform modifier.
    pub cmd: bool,
}

impl Mods {
    /// No modifier.
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        cmd: false,
    };

    /// The modifiers of both.
    pub fn union(self, other: Self) -> Self {
        Self {
            ctrl: self.ctrl || other.ctrl,
            alt: self.alt || other.alt,
            shift: self.shift || other.shift,
            cmd: self.cmd || other.cmd,
        }
    }
}

/// One key and its modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    key: String,
    mods: Mods,
}

impl Chord {
    /// Reads a chord such as `ctrl+shift+p`, `Option+Return` or `alt++`.
    pub fn parse(text: &str) -> Result<Self> {
        let text = checked(text)?;
        let (modifiers, name) = if text == "+" {
            ("", "+")
        } else if let Some(modifiers) = text.strip_suffix("++") {
            (modifiers, "+")
        } else {
            text.rsplit_once('+').unwrap_or(("", text))
        };
        let mut mods = Mods::NONE;
        for modifier in modifiers.split('+').filter(|_| !modifiers.is_empty()) {
            match modifier.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "shift" => mods.shift = true,
                "alt" | "option" | "meta" => mods.alt = true,
                "cmd" | "command" | "super" => mods.cmd = true,
                _ => return Err(Error::Invalid(CHORD)),
            }
        }
        Self::named(name, mods)
    }

    /// A chord from a key's name alone and `mods`, as a key picker has them.
    pub fn new(key: &str, mods: Mods) -> Result<Self> {
        Self::named(checked(key)?, mods)
    }

    /// The key that types `ch`, with `latch`: a capital is its letter with Shift.
    pub(super) fn for_typed(ch: char, latch: Mods) -> Self {
        let mut mods = latch;
        mods.shift |= ch.is_ascii_uppercase();
        let key = match ch {
            ' ' => "space".to_owned(),
            _ => ch.to_ascii_lowercase().to_string(),
        };
        Self { key, mods }
    }

    /// A built-in key's chord; the catalog's names are already GPUI's.
    pub(super) fn built_in(key: &'static str, mods: Mods) -> Self {
        Self {
            key: key.to_owned(),
            mods,
        }
    }

    fn named(name: &str, mut mods: Mods) -> Result<Self> {
        let name = name.trim();
        let lower = name.to_ascii_lowercase();
        let key = match lower.as_str() {
            "esc" => "escape",
            "return" => "enter",
            "bs" => "backspace",
            "backtab" => {
                mods.shift = true;
                "tab"
            }
            "minus" => "-",
            "comma" => ",",
            "period" => ".",
            "slash" => "/",
            "backslash" => "\\",
            "quote" => "'",
            "double_quote" | "double-quote" => "\"",
            "semicolon" => ";",
            "colon" => ":",
            "percent" => "%",
            "ampersand" => "&",
            "backtick" => "`",
            "plus" => "+",
            other if NAMED.iter().any(|(key, ..)| *key == other) => other,
            other if other.chars().count() == 1 => {
                mods.shift |= name.starts_with(|c: char| c.is_ascii_uppercase());
                other
            }
            other => {
                let number = function_key(other).ok_or(Error::Invalid(CHORD))?;
                return Ok(Self {
                    key: format!("f{number}"),
                    mods,
                });
            }
        };
        Ok(Self {
            key: key.to_owned(),
            mods,
        })
    }

    /// The key's GPUI name, without modifiers.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The modifiers.
    pub fn mods(&self) -> Mods {
        self.mods
    }

    /// The one spelling that the file stores, such as `ctrl+shift+p`.
    pub fn canonical(&self) -> String {
        let mut text = self.modifiers(["ctrl+", "alt+", "shift+", "cmd+"]);
        text.push_str(&self.key);
        text
    }

    /// The label on a key, such as `⌃⇧P`; at most eight cells.
    pub fn label(&self) -> String {
        let mut text = self.modifiers(["⌃", "⌥", "⇧", "⌘"]);
        match self.glyphs() {
            Some((label, _)) => text.push_str(label),
            None => text.push_str(&upper(&self.key)),
        }
        text
    }

    /// What VoiceOver says for the chord, such as `Control Shift P`.
    pub fn spoken(&self) -> String {
        let mut text = self.modifiers(["Control ", "Option ", "Shift ", "Command "]);
        match self.glyphs() {
            Some((_, spoken)) => text.push_str(spoken),
            None => text.push_str(&upper(&self.key)),
        }
        text
    }

    /// The chord with the latch's modifiers added.
    pub fn with_latch(&self, latch: Mods) -> Self {
        Self {
            key: self.key.clone(),
            mods: self.mods.union(latch),
        }
    }

    /// The text of a chord that only types; the terminal has no key for it.
    pub fn typed(&self) -> Option<String> {
        if self.mods.ctrl || self.mods.alt || self.mods.cmd {
            return None;
        }
        if self.key == "space" {
            return Some(" ".to_owned());
        }
        let mut chars = self.key.chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            return None;
        };
        Some(match (self.mods.shift, shifted_symbol(ch)) {
            (false, _) => self.key.clone(),
            (true, Some(symbol)) => symbol.to_string(),
            (true, None) => upper(&self.key),
        })
    }

    /// The chord as a hardware press names it: Shift with a symbol key is the
    /// symbol without Shift (herdr-uikit's keymap), which key bindings and the
    /// terminal's encoder expect.
    pub(super) fn pressed(mut self) -> Self {
        let mut chars = self.key.chars();
        if let (true, Some(ch), None) = (self.mods.shift, chars.next(), chars.next())
            && let Some(symbol) = shifted_symbol(ch)
        {
            self.key = symbol.to_string();
            self.mods.shift = false;
        }
        self
    }

    /// Whether the press ends a composition: interrupt and end of input are
    /// never an edit of marked text (`ends_composition` in the app).
    pub(super) fn ends_composition(&self) -> bool {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::NONE
        };
        self.mods == ctrl && matches!(self.key.as_str(), "c" | "d")
    }

    fn glyphs(&self) -> Option<(&'static str, &'static str)> {
        NAMED
            .iter()
            .find(|(key, ..)| *key == self.key)
            .map(|&(_, label, spoken)| (label, spoken))
    }

    /// `names` of the modifiers that are on, in the iPad's order.
    fn modifiers(&self, names: [&str; 4]) -> String {
        let Mods {
            ctrl,
            alt,
            shift,
            cmd,
        } = self.mods;
        [ctrl, alt, shift, cmd]
            .into_iter()
            .zip(names)
            .filter_map(|(on, name)| on.then_some(name))
            .collect()
    }
}

/// The key that types `text`, with `latch`, as a hardware press names it;
/// `None` for a text that no single key types.
pub fn latched(text: &str, latch: Mods) -> Option<Chord> {
    let mut chars = text.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return None;
    };
    (!ch.is_control()).then(|| Chord::for_typed(ch, latch).pressed())
}

/// What one typed character becomes under a Shift latch, `a` as `A` and `/`
/// as `?`; `None` as for `latched`.
pub fn shifted(text: &str) -> Option<String> {
    let shift = Mods {
        shift: true,
        ..Mods::NONE
    };
    latched(text, shift)?.typed()
}

/// `text` trimmed, if it is short and has no control or bidi character.
fn checked(text: &str) -> Result<&str> {
    let text = text.trim();
    if text.len() > SPELLING_BYTES {
        return Err(Error::TooLarge {
            what: CHORD,
            limit: SPELLING_BYTES,
        });
    }
    if text.chars().any(breaks_a_label) {
        return Err(Error::Invalid(CHORD));
    }
    Ok(text)
}

/// Whether `c` can break or reorder a label: control and bidi characters.
pub(super) fn breaks_a_label(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The number of `f1` to `f24`; leading zeros do not count.
fn function_key(name: &str) -> Option<u8> {
    let digits = name.strip_prefix('f')?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits
        .parse()
        .ok()
        .filter(|number| (1..=24).contains(number))
}

/// The capital of a one-character key, if it is one character too.
fn upper(key: &str) -> String {
    let mut chars = key.chars().flat_map(char::to_uppercase);
    match (key.chars().count(), chars.next(), chars.next()) {
        (1, Some(capital), None) => capital.to_string(),
        _ if key.starts_with('f') => key.to_ascii_uppercase(),
        _ => key.to_owned(),
    }
}

/// What Shift types on a US keyboard's symbol key.
fn shifted_symbol(key: char) -> Option<char> {
    const BASE: &str = "`1234567890-=[]\\;',./";
    const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";
    BASE.chars()
        .zip(SHIFTED.chars())
        .find_map(|(base, shifted)| (base == key).then_some(shifted))
}
