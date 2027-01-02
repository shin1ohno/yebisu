//! The keys at the end of the status bar while the software keyboard is
//! down, so that an agent's question can be answered with one touch: Escape,
//! Tab, the arrow key and Enter. The key bar itself goes down with the
//! keyboard, and the compact row keeps what a person put on it.

use super::{Entry, catalog};

/// The room between two of these keys, in points.
const GAP: f32 = 4.0;

/// One of the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    /// Escape.
    Escape,
    /// Tab.
    Tab,
    /// The arrow key: up, down, left and right in one (`Flick`).
    Arrows,
    /// Enter.
    Enter,
}

impl Quick {
    /// The keys from the left.
    const ORDER: [Self; 4] = [Self::Escape, Self::Tab, Self::Arrows, Self::Enter];
    /// The keys from the one that stays longest in a narrow bar.
    const KEEP: [Self; 4] = [Self::Enter, Self::Arrows, Self::Escape, Self::Tab];

    /// The key's width in points; each is 44 pt high.
    pub fn width(self) -> f32 {
        match self {
            Self::Escape | Self::Tab => 44.0,
            Self::Arrows => 72.0,
            Self::Enter => 52.0,
        }
    }

    /// The item id of the built-in key; `None` for the arrow key, whose ids
    /// are `Arrow::id`'s.
    pub fn id(self) -> Option<u32> {
        catalog::id_of(match self {
            Self::Escape => "esc",
            Self::Tab => "tab",
            Self::Enter => "enter",
            Self::Arrows => return None,
        })
    }
}

/// What a person has at hand to press a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// The software keyboard shows, with the key bar and Return.
    pub software_keyboard: bool,
    /// A hardware keyboard is attached.
    pub hardware_keyboard: bool,
    /// The last input was a finger's.
    pub touched: bool,
}

impl Reach {
    /// Whether the keys show: always without a keyboard, and with a hardware
    /// one while a finger is in use.
    pub fn shows_quick_keys(self) -> bool {
        !self.software_keyboard && (self.touched || !self.hardware_keyboard)
    }
}

/// The keys, from the left, that fit in `room` points. `row` has the keys of
/// the in-app row just below, if there is one: its Escape and Tab are not
/// drawn twice. Enter always is, because a row can be scrolled away from it.
pub fn quick_keys(room: f32, row: &[Entry]) -> Vec<Quick> {
    let on_row = |key: Quick| {
        matches!(key, Quick::Escape | Quick::Tab)
            && key.id().is_some_and(|id| row.contains(&Entry::Builtin(id)))
    };
    // Also for a width that is not a number.
    let room = room.max(0.0);
    let mut keys = Vec::new();
    for key in Quick::KEEP.into_iter().filter(|key| !on_row(*key)) {
        keys.push(key);
        if quick_width(&keys) > room {
            keys.pop();
            break;
        }
    }
    Quick::ORDER
        .into_iter()
        .filter(|key| keys.contains(key))
        .collect()
}

/// The width of `keys` beside each other, in points.
pub fn quick_width(keys: &[Quick]) -> f32 {
    let gaps = GAP * keys.len().saturating_sub(1) as f32;
    keys.iter().map(|key| key.width()).sum::<f32>() + gaps
}
