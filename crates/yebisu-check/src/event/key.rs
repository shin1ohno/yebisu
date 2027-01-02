//! Keys: one spelling for every recorder, where a key came from and what
//! yebisu did with it.
use serde::{Deserialize, Serialize};

/// A key's name in one spelling: GPUI's names (`escape`, `enter`, `backspace`,
/// `up`, `space`, `a`, `?`) after its modifiers in the order
/// `ctrl- alt- shift- cmd- fn-`. The recorder and the practice hosts name keys
/// apart from each other, so every comparison goes through here.
pub fn chord(name: &str) -> String {
    const ORDER: [&str; 5] = ["ctrl", "alt", "shift", "cmd", "fn"];
    let mut held = [false; ORDER.len()];
    let mut rest = name;
    // A lone `-` is a key, and so is the last one in `ctrl--`.
    while let Some((modifier, key)) = rest.split_once('-')
        && !key.is_empty()
    {
        let modifier = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 0,
            "alt" | "option" | "opt" => 1,
            "shift" => 2,
            "cmd" | "command" | "platform" | "super" => 3,
            "fn" | "function" => 4,
            _ => break,
        };
        if let Some(held) = held.get_mut(modifier) {
            *held = true;
        }
        rest = key;
    }
    let key = match rest.to_ascii_lowercase().as_str() {
        "esc" => "escape".to_owned(),
        "return" => "enter".to_owned(),
        "back" => "backspace".to_owned(),
        " " => "space".to_owned(),
        // `A` is the key `a` with Shift, but `Ctrl-C` is written so without it.
        lower if rest.len() == 1 && lower != rest => {
            held[2] |= !held[0] && !held[3];
            lower.to_owned()
        }
        lower if rest.is_ascii() => lower.to_owned(),
        _ => rest.to_owned(),
    };
    let mut spelled = String::new();
    for (name, held) in ORDER.iter().zip(held) {
        if held {
            spelled.push_str(name);
            spelled.push('-');
        }
    }
    spelled + &key
}

/// The key of a chord without its modifiers. A key-up is matched by this
/// part, because its modifiers may have been let go first.
pub fn base(chord: &str) -> &str {
    let mut rest = chord;
    while let Some((modifier, key)) = rest.split_once('-')
        && !key.is_empty()
        && matches!(modifier, "ctrl" | "alt" | "shift" | "cmd" | "fn")
    {
        rest = key;
    }
    rest
}

/// Where a key came from. Only `Hardware` proves a hardware keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// UIKit delivered a `UIPress` with a key.
    Hardware,
    /// Text without a press: the software keyboard, dictation, a paste.
    Software,
    /// yebisu's own keys above the software keyboard.
    KeyBar,
    /// A native menu command.
    Menu,
    /// A test drove it.
    Synthetic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyPhase {
    Down,
    Repeat,
    Up,
}

/// What yebisu did with a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Queued for the terminal.
    Terminal,
    /// Ran the named yebisu command.
    Command(String),
    /// Left to the input method.
    InputMethod,
    /// Went into yebisu's own field.
    Field,
    /// Consumed without effect.
    Swallowed,
    /// Refused, with the static reason.
    Dropped(String),
}
