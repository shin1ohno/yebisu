//! Settings › Key bar without its drawing: what is selected, the key editor
//! and what a change says. The keys themselves are `settings::key_rows`'s.
use yebisu_parity::{
    Error,
    key_rows::{
        Chord, CustomKey, Draft, Edit, Entry, KeyRows, Mods, Sends, Surface, Zone,
        catalog::{self, Action},
    },
};

/// The key editor's named keys, in the order it draws them.
const NAMED: [&str; 15] = [
    "enter",
    "escape",
    "tab",
    "space",
    "backspace",
    "delete",
    "insert",
    "home",
    "end",
    "pageup",
    "pagedown",
    "up",
    "down",
    "left",
    "right",
];
const FUNCTION: [&str; 12] = [
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
];
const LETTERS: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];
const SYMBOLS: [&str; 21] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "`", "-", "=", "[", "]", "\\", ";", "'", ",",
    ".", "/",
];

/// The key editor's picker, group by group.
pub(crate) const PICKER: [&[&str]; 4] = [&NAMED, &FUNCTION, &LETTERS, &SYMBOLS];

/// A step that asks once more, because it cannot be taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Confirm {
    ResetSurface,
    ResetAll,
    DeleteKey,
    /// Replace a file that could not be read.
    ReplaceFile,
}

/// The page's view state; it goes when the page closes.
#[derive(Debug)]
pub(crate) struct PageState {
    pub(crate) surface: Surface,
    pub(crate) selected: Option<Entry>,
    pub(crate) editor: Option<Editor>,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) notice: Option<String>,
}

impl Default for PageState {
    fn default() -> Self {
        Self::at(Surface::Row)
    }
}

impl PageState {
    pub(crate) fn at(surface: Surface) -> Self {
        Self {
            surface,
            selected: None,
            editor: None,
            confirm: None,
            notice: None,
        }
    }

    /// Where the selected key is, and its place among the keys there.
    pub(crate) fn place(&self, rows: &KeyRows) -> Option<(Entry, Zone, usize)> {
        let selected = self.selected?;
        [Zone::Keys, Zone::Menu].into_iter().find_map(|zone| {
            let entries = rows.entries(self.surface, zone);
            let index = entries.iter().position(|entry| *entry == selected)?;
            Some((selected, zone, index))
        })
    }

    /// Moves the selected key one place; `None` at the end of its list.
    pub(crate) fn step(&self, rows: &KeyRows, right: bool) -> Option<Edit> {
        let (entry, zone, index) = self.place(rows)?;
        let index = if right {
            let next = index + 1;
            (next < rows.entries(self.surface, zone).len()).then_some(next)?
        } else {
            index.checked_sub(1)?
        };
        Some(Edit::Move {
            surface: self.surface,
            entry,
            zone,
            index,
        })
    }

    /// Moves the selected key to the end of the other list; `None` for the
    /// arrow key and ⋯, which no menu can hold.
    pub(crate) fn across(&self, rows: &KeyRows) -> Option<Edit> {
        let (entry, zone, _) = self.place(rows)?;
        let zone = match (entry, zone) {
            (Entry::Arrows | Entry::More, _) => return None,
            (_, Zone::Keys) => Zone::Menu,
            (_, Zone::Menu) => Zone::Keys,
        };
        Some(Edit::Move {
            surface: self.surface,
            entry,
            zone,
            index: usize::MAX,
        })
    }

    /// Adds `entry` after the selected key, or before ⋯ and Hide at the end,
    /// so that they stay where a hand knows them. A full row puts it in ⋯.
    pub(crate) fn add(&self, rows: &KeyRows, entry: Entry) -> Edit {
        let keys = rows.entries(self.surface, Zone::Keys);
        let full = keys.len() >= rows.limit(self.surface, Zone::Keys);
        let movable = !matches!(entry, Entry::Arrows | Entry::More);
        let (zone, index) = match self.place(rows) {
            Some((_, Zone::Menu, index)) if movable => (Zone::Menu, index + 1),
            _ if full && movable => (Zone::Menu, usize::MAX),
            Some((_, Zone::Keys, index)) => (Zone::Keys, index + 1),
            _ => {
                let tail = |entry: &Entry| *entry == Entry::More || is_hide(*entry);
                let tail = keys.iter().rev().take_while(|entry| tail(entry)).count();
                (Zone::Keys, keys.len() - tail)
            }
        };
        Edit::Insert {
            surface: self.surface,
            entry,
            zone,
            index,
        }
    }
}

fn is_hide(entry: Entry) -> bool {
    matches!(entry, Entry::Builtin(id)
        if catalog::by_id(id).is_some_and(|key| key.action == Action::Hide))
}

/// The label and the spoken name of `entry` on the page.
pub(crate) fn face(rows: &KeyRows, entry: Entry) -> (String, String) {
    match entry {
        Entry::Arrows => ("← ↑ ↓ →".into(), catalog::ARROWS_LABEL.into()),
        Entry::More => (catalog::MORE_TITLE.into(), catalog::MORE_LABEL.into()),
        Entry::Builtin(_) | Entry::Custom(_) => match rows.button(entry, Mods::NONE) {
            // Hide is a symbol on the bar and has no label.
            Some(key) if key.label.is_empty() => {
                ("hide".into(), key.accessibility_label.into_owned())
            }
            Some(key) => (key.label.into_owned(), key.accessibility_label.into_owned()),
            None => Default::default(),
        },
    }
}

/// The title and the explanation of `surface`.
pub(crate) const fn surface_text(surface: Surface) -> (&'static str, &'static str) {
    match surface {
        Surface::Row => ("Key row", "Above the on-screen keyboard."),
        Surface::Bar => (
            "Shortcuts bar",
            "On the on-screen keyboard when the window is short, as on an iPad mini in landscape.",
        ),
        Surface::Compact => (
            "Compact row",
            "At the bottom of a narrow window. It scrolls.",
        ),
    }
}

/// The heading of a list of `surface`.
pub(crate) const fn zone_title(surface: Surface, zone: Zone) -> &'static str {
    match (surface, zone) {
        (Surface::Compact, Zone::Keys) => "FIRST GROUP",
        (Surface::Compact, Zone::Menu) => "SECOND GROUP",
        (_, Zone::Keys) => "KEYS",
        (_, Zone::Menu) => "⋯ MENU",
    }
}

/// What the page says when a change is refused.
pub(crate) fn refusal(error: &Error) -> String {
    match error {
        Error::Full(what) => format!(
            "{}. Remove a key first.",
            capital(&format!("{what} is full"))
        ),
        error => format!("{}.", capital(&error.to_string())),
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// What a key sends, in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Key,
    Text,
}

/// The key editor. Its three fields hold what is typed; the view reads them.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Editor {
    /// The key that is changed; `None` for a new one.
    pub(crate) id: Option<u32>,
    pub(crate) kind: Kind,
    pub(crate) mods: Mods,
    /// The picked key, by its GPUI name.
    pub(crate) key: Option<String>,
    /// A text with line breaks: the one-line field cannot hold it.
    pub(crate) lines: Option<String>,
    pub(crate) enter: bool,
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The text of a snippet can be private.
        f.debug_struct("Editor")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("key", &self.key)
            .field("lines", &self.lines.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

/// What the editor's fields start with.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Texts {
    pub(crate) label: String,
    pub(crate) name: String,
    pub(crate) text: String,
}

impl std::fmt::Debug for Texts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // As for `Editor`: a snippet can be private.
        f.debug_struct("Texts").finish_non_exhaustive()
    }
}

impl Editor {
    pub(crate) fn new() -> Self {
        Self {
            id: None,
            kind: Kind::Key,
            mods: Mods::NONE,
            key: None,
            lines: None,
            enter: false,
        }
    }

    /// The editor of `key`; `None` for a key of a later build.
    pub(crate) fn of(key: &CustomKey) -> Option<(Self, Texts)> {
        let draft = key.draft()?;
        let mut editor = Self {
            id: Some(key.id()),
            ..Self::new()
        };
        let mut texts = Texts {
            label: draft.label,
            name: draft.name,
            text: String::new(),
        };
        match draft.sends {
            Sends::Chord(spelling) => {
                let chord = Chord::parse(&spelling).ok()?;
                editor.mods = chord.mods();
                editor.key = Some(chord.key().to_owned());
                // Made from the chord, they follow it when it is changed.
                if texts.label == chord.label() {
                    texts.label.clear();
                }
                if texts.name == chord.spoken() {
                    texts.name.clear();
                }
            }
            Sends::Text { text, enter } => {
                editor.kind = Kind::Text;
                editor.enter = enter;
                if text.contains('\n') {
                    editor.lines = Some(text);
                } else {
                    texts.text = text;
                }
                if texts.name == texts.label {
                    texts.name.clear();
                }
            }
        }
        Some((editor, texts))
    }

    /// Whether closing the editor, which began with `start`, would lose
    /// something. A new key with nothing in it has nothing to lose, whatever
    /// kind of key it would be.
    pub(crate) fn unsaved(&self, texts: &Texts, start: &(Self, Texts)) -> bool {
        let (editor, begun) = start;
        let kind = (self.kind, self.enter) != (editor.kind, editor.enter);
        texts != begun
            || (self.mods, &self.key, &self.lines) != (editor.mods, &editor.key, &editor.lines)
            || (self.id.is_some() && kind)
    }

    /// The picked chord's label, such as `⌃⇧P`.
    pub(crate) fn chord_label(&self) -> Option<String> {
        let chord = Chord::new(self.key.as_deref()?, self.mods).ok()?;
        Some(chord.label())
    }

    /// Takes a pasted text: one line goes to the field, which gets it back.
    pub(crate) fn take_paste(&mut self, text: String) -> Option<String> {
        if text.contains(['\n', '\r']) {
            self.lines = Some(text);
            return None;
        }
        self.lines = None;
        Some(text)
    }

    /// The key to save, or why it cannot be saved yet.
    pub(crate) fn draft(&self, texts: Texts) -> Result<Draft, &'static str> {
        let sends = match self.kind {
            Kind::Key => {
                let key = self.key.as_deref().ok_or("Choose a key.")?;
                let chord = Chord::new(key, self.mods).map_err(|_| "Choose another key.")?;
                Sends::Chord(chord.canonical())
            }
            Kind::Text => {
                let text = self.lines.clone().unwrap_or(texts.text);
                if text.is_empty() {
                    return Err("Type or paste the text that the key sends.");
                }
                if texts.label.trim().is_empty() && (self.enter || text.chars().count() > 1) {
                    // Never made from a longer text, which can be private.
                    return Err("Type a label for the key.");
                }
                Sends::Text {
                    text,
                    enter: self.enter,
                }
            }
        };
        Ok(Draft {
            label: texts.label,
            name: texts.name,
            sends,
        })
    }
}

#[cfg(test)]
#[path = "key_rows_tests.rs"]
mod tests;
