//! How terminals are drawn besides their font and theme: Settings › Display.
//! The two-way choices are stored with the others (`input_options::FIELDS`),
//! the cursor's shape by name here. A missing key, or a name this build does
//! not know, loads the default and never fails the file; the default is not
//! written.
use super::input_options::Field;
use serde_json::{Map, Value};

/// The cursor of a program that chose none (DECSCUSR 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CursorStyle {
    #[default]
    Block,
    Bar,
    Underline,
}

impl CursorStyle {
    pub(crate) const ALL: [Self; 3] = [Self::Block, Self::Bar, Self::Underline];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Block => "Block",
            Self::Bar => "Bar",
            Self::Underline => "Underline",
        }
    }

    const fn key(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Bar => "bar",
            Self::Underline => "underline",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerminalLook {
    pub cursor: CursorStyle,
    /// The cursor blinks, unless the program asked for a steady one.
    pub cursor_blink: bool,
    /// Terminals keep their colors and cursor but show no text or image, for
    /// a screen others see.
    pub text_hidden: bool,
}

pub(super) const CURSOR_BLINK: Field = Field {
    key: "cursor_blink",
    off: "steady",
    on: "blinking",
    default: false,
    get: |values| values.terminal_look.cursor_blink,
    set: |values, on| values.terminal_look.cursor_blink = on,
};
pub(super) const TERMINAL_TEXT: Field = Field {
    key: "terminal_text",
    off: "shown",
    on: "hidden",
    default: false,
    get: |values| values.terminal_look.text_hidden,
    set: |values, on| values.terminal_look.text_hidden = on,
};

const CURSOR_STYLE: &str = "cursor_style";

pub(super) fn load(document: &Value) -> CursorStyle {
    let stored = document.get(CURSOR_STYLE).and_then(Value::as_str);
    CursorStyle::ALL
        .into_iter()
        .find(|style| stored == Some(style.key()))
        .unwrap_or_default()
}

pub(super) fn save(document: &mut Map<String, Value>, style: CursorStyle) {
    if style == CursorStyle::default() {
        document.remove(CURSOR_STYLE);
    } else {
        document.insert(CURSOR_STYLE.to_owned(), Value::from(style.key()));
    }
}

#[cfg(test)]
#[path = "terminal_look_tests.rs"]
mod tests;
