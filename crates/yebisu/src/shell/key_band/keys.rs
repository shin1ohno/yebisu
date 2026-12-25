//! The terminal keys over the software keyboard (#229, #276 layout D): one
//! list of keys, and where each surface puts them. The accessory row has
//! every key but the … menu's, the four arrows as one flick arrow key; the
//! shortcuts bar, narrowed to seven items for a docked keyboard in a short
//! window, keeps ctrl, alt, esc, tab, the arrow key and ⌘, and moves the
//! symbols to the top of its … menu. Compact windows draw every key in their
//! own scrolling row (`band_order`).
use yebisu_input::Mods;

/// What a key does. Control, Alt and Command latch for the next key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Key(&'static str),
    Text(&'static str),
    Control,
    Alt,
    Command,
    Paste,
    /// The host's Herdr prefix (its first `[keys].prefix`).
    Prefix,
    Hide,
}

impl Action {
    /// The modifier a key latches, if it does.
    pub(crate) const fn latch(self) -> Option<Mods> {
        match self {
            Self::Control => Some(Mods::CONTROL),
            Self::Alt => Some(Mods::ALT),
            Self::Command => Some(Mods::COMMAND),
            Self::Key(_) | Self::Text(_) | Self::Paste | Self::Prefix | Self::Hide => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Key {
    /// The stable name: the QA identifier is `key-band-<name>` on the
    /// compact row and `key-bar-<name>` on the accessory row and the bar;
    /// the row's and the bar's item id is the key's index in `ALL`.
    pub(crate) name: &'static str,
    /// The label of the compact row's and the accessory row's key.
    pub(crate) label: &'static str,
    /// The shortcuts bar's SF Symbol; `None` shows `label`. ctrl has none,
    /// so it never reads as ^.
    pub(crate) symbol: Option<&'static str>,
    pub(crate) accessibility_label: &'static str,
    pub(crate) action: Action,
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

/// Every key once. Groups below index into this list.
pub(crate) const ALL: [Key; 23] = [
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

/// One place on the accessory row or the shortcuts bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// The key `ALL[index]`.
    Key(usize),
    /// The flick arrow key: `ARROWS`' four keys in one.
    Arrows,
    /// The … menu.
    More,
}

use Slot::{Arrows, Key as K, More};

/// The accessory row, left to right (#276 layout D, owner 2026-11-29): ctrl
/// alt esc tab ` ^ \ [ ] < >, the arrow key, ⌘, ⋯ and Hide.
pub(crate) const ROW: [Slot; 15] = [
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
pub(crate) const ROW_MENU: [usize; 6] = [16, 17, 18, 19, 20, 21];
/// The narrowed shortcuts bar's leading group: ctrl ⌥ ⎋ ⇥.
pub(crate) const BAR_LEADING: [&[Slot]; 1] = [&[K(0), K(1), K(2), K(3)]];
/// The bar's trailing groups: the arrow key, ⌘ and ….
pub(crate) const BAR_TRAILING: [&[Slot]; 3] = [&[Arrows], &[K(15)], &[More]];
/// The bar's … menu: the symbols first, then the row's menu and Hide.
pub(crate) const BAR_MENU: [usize; 14] = [4, 5, 6, 7, 8, 9, 10, 16, 17, 18, 19, 20, 21, 22];
/// The arrow key's keys: up, down, left and right.
pub(crate) const ARROWS: [usize; 4] = [12, 13, 11, 14];
/// The arrow key's QA identifier and label.
pub(crate) const ARROWS_NAME: &str = "arrows";
pub(crate) const ARROWS_LABEL: &str = "Arrow keys";

/// The … button's QA identifier, row label, bar symbol and label.
pub(crate) const MORE_NAME: &str = "more";
pub(crate) const MORE_TITLE: &str = "⋯";
pub(crate) const MORE_SYMBOL: &str = "ellipsis.circle";
pub(crate) const MORE_LABEL: &str = "More keys";

/// The key with bar item `id`, if any.
pub(crate) fn by_id(id: u32) -> Option<&'static Key> {
    ALL.get(usize::try_from(id).ok()?)
}

/// The bar item id of `ALL[index]`.
pub(crate) fn id(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// Where the compact row's second group, the keys of the menus, starts.
pub(crate) const MENU_START: usize = 16;

/// The compact row's keys in order: every key, the menus' last.
pub(crate) fn band_order() -> impl Iterator<Item = &'static Key> {
    ALL.iter()
}
