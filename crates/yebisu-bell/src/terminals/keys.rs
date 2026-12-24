//! Key names, in the syntax of Herdr 1: `enter`, `ctrl+c`, `f5`, or one
//! character.

use crate::herdr::core::attach::Modes;
use std::time::Duration;

/// Named keys besides single characters.
const NAMED: &[&str] = &[
    // keep-sorted start
    "backspace",
    "backtick",
    "down",
    "enter",
    "esc",
    "left",
    "minus",
    "plus",
    "right",
    "slash",
    "space",
    "tab",
    "up",
    // keep-sorted end
];
const MODIFIERS: &[&str] = &["alt", "ctrl", "shift"];

/// Whether `key` is one key: modifiers joined by `+`, then a named key, a
/// function key, or one printable character.
pub(super) fn valid(key: &str) -> bool {
    if key.is_empty() || key.len() > 32 {
        return false;
    }
    let mut parts: Vec<&str> = key.split('+').collect();
    let Some(last) = parts.pop() else {
        return false;
    };
    let modifiers_ok = parts.iter().all(|part| MODIFIERS.contains(part));
    let mut chars = last.chars();
    let single = matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_control() && !c.is_whitespace());
    let function = last
        .strip_prefix('f')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=12).contains(&number));
    modifiers_ok && (single || function || NAMED.contains(&last))
}

/// Between two keys: some programs read an escape sequence and a key that
/// follows at once as one key. herdr-core uses the same time.
pub(super) const GAP: Duration = Duration::from_millis(30);

/// One valid key as herdr-core takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Stroke {
    /// A name of `terminal.keys`.
    Key(String),
    /// A character that no plain keyboard has a key for.
    Text(String),
}

impl Stroke {
    /// What herdr-core sends for this key, where that is known here: the keys
    /// of a phone, in the modes programs use. Others are left to the core.
    pub(super) fn bytes(&self, modes: Modes) -> Option<Vec<u8>> {
        let name = match self {
            Self::Text(text) => return Some(text.clone().into_bytes()),
            Self::Key(name) => name.as_str(),
        };
        // Every key as an escape code, or keys that carry their text.
        if modes.kitty > 7 || modes.other_keys {
            return None;
        }
        let kitty = modes.kitty != 0;
        let single = |name: &str| {
            let mut characters = name.chars();
            characters.next().filter(|_| characters.next().is_none())
        };
        let text = match name {
            "enter" => "\r".to_owned(),
            "tab" => "\t".to_owned(),
            "backspace" => "\x7f".to_owned(),
            "space" => " ".to_owned(),
            "esc" if kitty => "\x1b[27u".to_owned(),
            "esc" => "\x1b".to_owned(),
            "shift+tab" if kitty => "\x1b[9;2u".to_owned(),
            "shift+tab" => "\x1b[Z".to_owned(),
            "up" => cursor('A', modes),
            "down" => cursor('B', modes),
            "right" => cursor('C', modes),
            "left" => cursor('D', modes),
            _ => match (name.strip_prefix("ctrl+").and_then(single), single(name)) {
                (Some(letter @ 'a'..='z'), _) if kitty => {
                    format!("\x1b[{};5u", u32::from(letter))
                }
                // Tab and Enter, which are other keys.
                (Some('i' | 'm'), _) => return None,
                (Some(letter @ 'a'..='z'), _) => {
                    return Some(vec![u8::try_from(letter).ok()? & 0x1f]);
                }
                (_, Some(character)) => character.to_string(),
                _ => return None,
            },
        };
        Some(text.into_bytes())
    }

    /// The name for `terminal.keys`.
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Key(name) | Self::Text(name) => name,
        }
    }
}

fn cursor(letter: char, modes: Modes) -> String {
    // Flag 2 also reports releases, and a press then says that it is one.
    if modes.kitty & 2 != 0 {
        format!("\x1b[1;1:1{letter}")
    } else if modes.application && modes.kitty == 0 {
        format!("\x1bO{letter}")
    } else {
        format!("\x1b[{letter}")
    }
}

/// `key` for herdr-core, which has no word for `plus` and reads every name in
/// lower case; `None` when it cannot press it.
pub(super) fn stroke(key: &str) -> Option<Stroke> {
    let (modifiers, last) = match key.rsplit_once('+') {
        Some((modifiers, last)) => (Some(modifiers), last),
        None => (None, key),
    };
    let last = match last {
        "backtick" => "`",
        "minus" => "-",
        "plus" => "+",
        "slash" => "/",
        other => other,
    };
    let press = |modifiers: Option<&str>, name: &str| {
        Some(Stroke::Key(match modifiers {
            Some(modifiers) => format!("{modifiers}+{name}"),
            None => name.to_owned(),
        }))
    };
    let mut characters = last.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        let plain = character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || "`\\[],=-.';/".contains(character);
        if character.is_ascii_uppercase() {
            let lower = format!("shift+{}", character.to_ascii_lowercase());
            return press(modifiers, &lower);
        }
        if !plain {
            return modifiers.is_none().then(|| Stroke::Text(last.to_owned()));
        }
    }
    press(modifiers, last)
}
