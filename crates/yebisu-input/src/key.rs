//! A hardware or software key press, named as GPUI names it.

/// Modifier keys, one bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods(u8);

impl Mods {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1);
    pub const CONTROL: Self = Self(2);
    pub const ALT: Self = Self(4);
    pub const COMMAND: Self = Self(8);
    pub const FUNCTION: Self = Self(16);

    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0 && other.0 != 0
    }
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
    /// Exactly these modifiers and no others.
    pub const fn only(self, other: Self) -> bool {
        self.0 == other.0
    }
}

/// One key press. `text` is what the key types with its modifiers, if it
/// types anything; a control character is not text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stroke {
    pub key: String,
    pub mods: Mods,
    pub text: Option<String>,
}

impl Stroke {
    pub fn new(key: &str, mods: Mods) -> Self {
        Self {
            key: key.into(),
            mods,
            text: None,
        }
    }
    /// A key that types `text`.
    pub fn typing(key: &str, text: &str) -> Self {
        Self {
            key: key.into(),
            mods: Mods::NONE,
            text: Some(text.into()),
        }
    }
    /// The press that would have typed `text`, for text that arrived without
    /// one (software keyboard) and meets a latch or a prefix. `None` when no
    /// single key types it.
    pub fn from_text(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let (Some(char), None) = (chars.next(), chars.next()) else {
            return None;
        };
        if char.is_control() {
            return None;
        }
        let lower = char.to_lowercase().to_string();
        let shifted = char.is_ascii_uppercase();
        Some(Self {
            key: if char == ' ' { "space".into() } else { lower },
            mods: if shifted { Mods::SHIFT } else { Mods::NONE },
            text: Some(text.into()),
        })
    }

    /// The characters this press types by itself: printable text without
    /// Control, Command or Function.
    pub fn plain_text(&self, option_is_alt: bool) -> Option<&str> {
        if self.mods.has(Mods::CONTROL)
            || self.mods.has(Mods::COMMAND)
            || self.mods.has(Mods::FUNCTION)
            || (option_is_alt && self.mods.has(Mods::ALT))
        {
            return None;
        }
        self.text
            .as_deref()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
    }

    /// Whether the keyboard layout may hold this key back to put an accent
    /// on the next one. UIKit alone knows; such a key goes to UIKit.
    pub fn may_be_dead(&self) -> bool {
        if self.mods.has(Mods::CONTROL) || self.mods.has(Mods::COMMAND) {
            return false;
        }
        match self.text.as_deref() {
            Some(text) => text.chars().any(|char| DEAD.contains(&char)),
            None => {
                self.mods.has(Mods::ALT) && matches!(self.key.as_str(), "e" | "u" | "i" | "n" | "`")
                    || self.key.chars().count() == 1
            }
        }
    }

    /// Return, Escape and Delete are the input source's while it composes.
    pub(crate) fn edits(&self) -> bool {
        self.mods.is_empty() && matches!(self.key.as_str(), "enter" | "escape" | "backspace")
    }

    /// Control-C and Control-D mean "interrupt" and "end of input" to the
    /// program, never an edit of a composition.
    pub fn interrupts(&self) -> bool {
        self.mods.only(Mods::CONTROL) && matches!(self.key.as_str(), "c" | "d")
    }
}

/// Characters some layout types with a dead key. The ASCII ones are ordinary
/// keys on a US layout, where UIKit types them at once.
const DEAD: &[char] = &[
    '\'', '"', '^', '`', '~', '\u{a8}', '\u{af}', '\u{b4}', '\u{b8}', '\u{2c6}', '\u{2c7}',
    '\u{2d8}', '\u{2d9}', '\u{2da}', '\u{2db}', '\u{2dc}', '\u{2dd}',
];
