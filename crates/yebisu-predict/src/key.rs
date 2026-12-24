//! What the user did, after the input layer decided it goes to the terminal.

/// Modifier keys held with a named key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Command, Super or Meta: terminals rarely receive it.
    pub other: bool,
}

impl Mods {
    pub const NONE: Self = Self {
        shift: false,
        ctrl: false,
        alt: false,
        other: false,
    };

    pub fn is_none(self) -> bool {
        self == Self::NONE
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Named {
    // keep-sorted start
    BackTab,
    Backspace,
    Delete,
    Down,
    End,
    Enter,
    Esc,
    Home,
    Insert,
    Left,
    PageDown,
    PageUp,
    Right,
    Tab,
    Up,
    // keep-sorted end
}

/// One input event sent to the program, in the order it was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// Typed text: one key, or a whole IME commit of several characters.
    Text(String),
    /// A paste. Programs may fold, bracket or reject it.
    Paste(String),
    Named(Named, Mods),
    /// A character with Control or Alt held (never plain text).
    Chord(char, Mods),
    /// Anything else that may change the screen (function keys, mouse).
    Other,
}
