//! The built-in keys (#229, #276 layout D): one list, and where each default
//! surface puts them. The accessory row has every key but the … menu's, the
//! four arrows as one flick arrow key; the shortcuts bar, narrowed to seven
//! items for a docked keyboard in a short window, keeps ctrl, alt, esc, tab,
//! the arrow key and ⌘, and moves the symbols to the top of its … menu.
//! Compact windows draw every key in their own scrolling row (`band_order`).
//!
//! The ids of `ALL` are 0 to 22 and never move. `EXTRA` has the keys that a
//! person can add; they are on no default surface.

use super::Mods;

/// What a key does; Control, Alt, Shift and Command latch for the next key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The press of a named key, with the latch.
    Key(&'static str),
    /// The press of a named key with modifiers of its own, with the latch.
    Chord(&'static str, Mods),
    /// One character, typed, or pressed as a key with the latch.
    Text(&'static str),
    /// Latches Control.
    Control,
    /// Latches Alt.
    Alt,
    /// Latches Shift.
    Shift,
    /// Latches Command.
    Command,
    /// Pastes the system clipboard.
    Paste,
    /// Sends the host's Herdr prefix (its first `[keys].prefix`).
    Prefix,
    /// Hides the software keyboard.
    Hide,
    /// Opens the compose sheet.
    Compose,
    /// Does what the custom key with this id does.
    Custom(u32),
}

/// One built-in key.
#[derive(Debug, PartialEq, Eq)]
pub struct Key {
    /// The stable name: the file stores it, and QA identifiers end in it.
    pub name: &'static str,
    /// The label on the compact row and the accessory row.
    pub label: &'static str,
    /// The shortcuts bar's SF Symbol; `None` shows `label`.
    pub symbol: Option<&'static str>,
    /// What VoiceOver says, and the key's title in the … menu.
    pub accessibility_label: &'static str,
    /// What a press does.
    pub action: Action,
}

const fn key(
    name: &'static str,
    label: &'static str,
    symbol: Option<&'static str>,
    accessibility_label: &'static str,
    action: Action,
) -> Key {
    Key {
        name,
        label,
        symbol,
        accessibility_label,
        action,
    }
}

/// Every key of the default surfaces once; the tables below index into it.
// ctrl has no symbol, so it never reads as ^.
pub const ALL: [Key; 23] = [
    key("ctrl", "ctrl", None, "Control", Action::Control),
    key("alt", "alt", Some("option"), "Alt", Action::Alt),
    key(
        "esc",
        "esc",
        Some("escape"),
        "Escape",
        Action::Key("escape"),
    ),
    key(
        "tab",
        "tab",
        Some("arrow.right.to.line"),
        "Tab",
        Action::Key("tab"),
    ),
    key("backtick", "`", None, "Backtick", Action::Text("`")),
    key("caret", "^", None, "Caret", Action::Text("^")),
    key("backslash", "\\", None, "Backslash", Action::Text("\\")),
    key("bracket-left", "[", None, "Left bracket", Action::Text("[")),
    key(
        "bracket-right",
        "]",
        None,
        "Right bracket",
        Action::Text("]"),
    ),
    key("less", "<", None, "Less than", Action::Text("<")),
    key("greater", ">", None, "Greater than", Action::Text(">")),
    key(
        "left",
        "←",
        Some("arrowtriangle.left"),
        "Left arrow",
        Action::Key("left"),
    ),
    key(
        "up",
        "↑",
        Some("arrowtriangle.up"),
        "Up arrow",
        Action::Key("up"),
    ),
    key(
        "down",
        "↓",
        Some("arrowtriangle.down"),
        "Down arrow",
        Action::Key("down"),
    ),
    key(
        "right",
        "→",
        Some("arrowtriangle.right"),
        "Right arrow",
        Action::Key("right"),
    ),
    key("cmd", "⌘", Some("command"), "Command", Action::Command),
    key(
        "paste",
        "Paste",
        Some("doc.on.clipboard"),
        "Paste",
        Action::Paste,
    ),
    key(
        "prefix",
        "prefix",
        Some("command.square"),
        "Herdr prefix",
        Action::Prefix,
    ),
    key("pipe", "|", None, "Vertical bar", Action::Text("|")),
    key("tilde", "~", None, "Tilde", Action::Text("~")),
    key("slash", "/", None, "Slash", Action::Text("/")),
    key("minus", "-", None, "Hyphen", Action::Text("-")),
    key(
        "hide",
        "",
        Some("keyboard.chevron.compact.down"),
        "Hide keyboard",
        Action::Hide,
    ),
];

/// The id of the first key of `EXTRA`.
pub const EXTRA_FIRST: u32 = 100;

const SHIFT: Mods = Mods {
    shift: true,
    ..Mods::NONE
};

/// The keys that a person can add; new ones go last, so ids never move.
pub const EXTRA: [Key; 21] = [
    key("page-up", "pgup", None, "Page Up", Action::Key("pageup")),
    key(
        "page-down",
        "pgdn",
        None,
        "Page Down",
        Action::Key("pagedown"),
    ),
    key("home", "home", None, "Home", Action::Key("home")),
    key("end", "end", None, "End", Action::Key("end")),
    key(
        "enter",
        "enter",
        Some("return"),
        "Enter",
        Action::Key("enter"),
    ),
    key(
        "forward-delete",
        "del",
        None,
        "Forward Delete",
        Action::Key("delete"),
    ),
    key("f1", "F1", None, "F1", Action::Key("f1")),
    key("f2", "F2", None, "F2", Action::Key("f2")),
    key("f3", "F3", None, "F3", Action::Key("f3")),
    key("f4", "F4", None, "F4", Action::Key("f4")),
    key("f5", "F5", None, "F5", Action::Key("f5")),
    key("f6", "F6", None, "F6", Action::Key("f6")),
    key("f7", "F7", None, "F7", Action::Key("f7")),
    key("f8", "F8", None, "F8", Action::Key("f8")),
    key("f9", "F9", None, "F9", Action::Key("f9")),
    key("f10", "F10", None, "F10", Action::Key("f10")),
    key("f11", "F11", None, "F11", Action::Key("f11")),
    key("f12", "F12", None, "F12", Action::Key("f12")),
    key(
        "shift-tab",
        "⇧tab",
        Some("arrow.left.to.line"),
        "Shift Tab",
        Action::Chord("tab", SHIFT),
    ),
    key(
        "compose",
        "✎",
        Some("square.and.pencil"),
        "Compose",
        Action::Compose,
    ),
    // The word, as ctrl: ⇧ alone would read as an arrow beside the arrows.
    key("shift", "shift", Some("shift"), "Shift", Action::Shift),
];

/// One place on the accessory row or the shortcuts bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The key `ALL[index]`.
    Key(usize),
    /// The flick arrow key: `ARROWS`' four keys in one.
    Arrows,
    /// The … menu.
    More,
}

use Slot::{Arrows, Key as K, More};

/// The default accessory row (#276 layout D, owner 2026-11-29).
pub const ROW: [Slot; 15] = [
    K(0),
    K(1),
    K(2),
    K(3),
    K(4),
    K(5),
    K(6),
    K(7),
    K(8),
    K(9),
    K(10),
    Arrows,
    K(15),
    More,
    K(22),
];
/// The row's ⋯ menu: Paste, the Herdr prefix and | ~ / -.
pub const ROW_MENU: [usize; 6] = [16, 17, 18, 19, 20, 21];
/// The narrowed shortcuts bar's leading group: ctrl ⌥ ⎋ ⇥.
pub const BAR_LEADING: [&[Slot]; 1] = [&[K(0), K(1), K(2), K(3)]];
/// The bar's trailing groups: the arrow key, ⌘ and ….
pub const BAR_TRAILING: [&[Slot]; 3] = [&[Arrows], &[K(15)], &[More]];
/// The bar's … menu: the symbols first, then the row's menu and Hide.
pub const BAR_MENU: [usize; 14] = [4, 5, 6, 7, 8, 9, 10, 16, 17, 18, 19, 20, 21, 22];
/// The arrow key's keys: up, down, left and right.
pub const ARROWS: [usize; 4] = [12, 13, 11, 14];
/// The arrow key's name.
pub const ARROWS_NAME: &str = "arrows";
/// What VoiceOver says for the arrow key.
pub const ARROWS_LABEL: &str = "Arrow keys";

/// The … button's name.
pub const MORE_NAME: &str = "more";
/// The … button's label on the accessory row.
pub const MORE_TITLE: &str = "⋯";
/// The … button's SF Symbol on the shortcuts bar.
pub const MORE_SYMBOL: &str = "ellipsis.circle";
/// What VoiceOver says for the … button.
pub const MORE_LABEL: &str = "More keys";

/// The built-in key with item `id`, if any.
pub fn by_id(id: u32) -> Option<&'static Key> {
    let (list, index): (&'static [Key], u32) = match id.checked_sub(EXTRA_FIRST) {
        Some(index) => (&EXTRA, index),
        None => (&ALL, id),
    };
    list.get(usize::try_from(index).ok()?)
}

/// The item id of `ALL[index]`.
pub fn id(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// The ids of every built-in key: `ALL`, then `EXTRA`.
pub fn ids() -> impl Iterator<Item = u32> {
    (0..id(ALL.len())).chain(EXTRA_FIRST..EXTRA_FIRST + id(EXTRA.len()))
}

/// The names of every built-in key, in the order of `ids`.
pub fn names() -> impl Iterator<Item = &'static str> {
    ids().filter_map(|id| by_id(id).map(|key| key.name))
}

/// The id of the built-in key that has `name`.
pub fn id_of(name: &str) -> Option<u32> {
    ids().find(|&id| by_id(id).is_some_and(|key| key.name == name))
}

/// Where the compact row's second group, the keys of the menus, starts.
pub const MENU_START: usize = 16;

/// The compact row's default keys in order: every key, the menus' last.
pub fn band_order() -> impl Iterator<Item = &'static Key> {
    ALL.iter()
}
