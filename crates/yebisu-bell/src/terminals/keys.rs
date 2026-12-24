//! Key names, in the syntax of Herdr 1: `enter`, `ctrl+c`, `f5`, or one
//! character.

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

/// One valid key as herdr-core takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Stroke {
    /// A name of `terminal.keys`.
    Key(String),
    /// A character that no plain keyboard has a key for.
    Text(String),
}

impl Stroke {
    pub(super) const fn is_text(&self) -> bool {
        matches!(self, Self::Text(_))
    }

    pub(super) fn word(&self) -> &str {
        match self {
            Self::Key(word) | Self::Text(word) => word,
        }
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
