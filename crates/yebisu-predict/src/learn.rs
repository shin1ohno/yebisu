//! What this connection has shown about its programs: which prompts echo,
//! and which kinds of edit came out as guessed. Hashes and counts only.

use crate::{Key, Named, grid::Grid, line::Line, trust::Trust};
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    fmt,
    hash::{Hash, Hasher},
};

/// Prompts remembered; the oldest knowledge goes first by clearing all.
const MAX_PROMPTS: usize = 512;
/// Right guesses in a row, unseen by the user, that clear a wrong one.
const RETRY: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Edit {
    // keep-sorted start
    Accept,
    Backspace,
    BackspaceInside,
    /// A key that does what the user's own files say.
    Bound(Named),
    Choose,
    Delete,
    End,
    Escape,
    First(Mark),
    Home,
    Insert,
    InsertInside,
    KillEnd,
    KillNext,
    KillPart,
    KillStart,
    KillWord,
    MoveLeft,
    MoveRight,
    Newline,
    NewWords,
    Paste,
    Redraw,
    RowBreak,
    RowDown,
    RowEnd,
    RowStart,
    RowUp,
    Submit,
    Wide,
    WordLeft,
    WordRight,
    Wrap,
    // keep-sorted end
}

/// A character that some programs take as a command, unprinted.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Mark(char);

impl From<char> for Mark {
    fn from(c: char) -> Self {
        Self(c)
    }
}

impl fmt::Debug for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("#")
    }
}

impl Edit {
    /// Edits that every input box takes the same way: a box that shows no
    /// typing at all is mute instead.
    fn is_plain(self) -> bool {
        matches!(
            self,
            Self::Backspace
                | Self::BackspaceInside
                | Self::Insert
                | Self::InsertInside
                | Self::MoveLeft
                | Self::MoveRight
                | Self::Wide
        )
    }

    /// Edits whose meaning differs between programs: one right guess has to
    /// be seen before the next is drawn.
    pub(crate) fn needs_proof(self) -> bool {
        matches!(
            self,
            Self::Bound(_)
                | Self::Home
                | Self::End
                | Self::KillEnd
                | Self::KillStart
                | Self::KillWord
                | Self::WordLeft
                | Self::WordRight
                | Self::Paste
                | Self::Delete
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Record {
    good: u32,
    bad: u32,
    streak: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Learned {
    echoing: HashMap<u64, u32>,
    /// Boxes that were seen to ignore typing; the next echo clears them.
    mute: HashSet<u64>,
    edits: HashMap<(u64, Edit), Record>,
}

impl Learned {
    pub(crate) fn echoed(&mut self, prompt: u64) {
        if self.echoing.len() >= MAX_PROMPTS {
            self.echoing.clear();
        }
        self.mute.remove(&prompt);
        let count = self.echoing.entry(prompt).or_default();
        *count = count.saturating_add(1);
    }

    pub(crate) fn silent(&mut self, prompt: u64) {
        self.echoing.remove(&prompt);
        if self.mute.len() >= MAX_PROMPTS {
            self.mute.clear();
        }
        self.mute.insert(prompt);
    }

    pub(crate) fn is_mute(&self, prompt: u64) -> bool {
        self.mute.contains(&prompt)
    }

    pub(crate) fn echoes(&self, prompt: u64) -> bool {
        self.echoing.contains_key(&prompt)
    }

    pub(crate) fn right(&mut self, prompt: u64, edit: Edit) {
        if self.edits.len() >= MAX_PROMPTS {
            self.edits.clear();
        }
        let record = self.edits.entry((prompt, edit)).or_default();
        record.good = record.good.saturating_add(1);
        record.streak = record.streak.saturating_add(1);
    }

    pub(crate) fn wrong(&mut self, prompt: u64, edit: Edit) {
        if self.edits.len() >= MAX_PROMPTS {
            self.edits.clear();
        }
        let record = self.edits.entry((prompt, edit)).or_default();
        record.bad = record.bad.saturating_add(1);
        record.streak = 0;
    }

    /// Whether a guess of this kind may be drawn. `boxed`: the program is
    /// one whose keys are known, so only its version may differ.
    /// `known`: what the key does was observed on this very line editor.
    pub(crate) fn reliable(&self, prompt: u64, edit: Edit, boxed: bool, known: bool) -> bool {
        if boxed && edit.is_plain() {
            return true;
        }
        match self.edits.get(&(prompt, edit)) {
            // Kinds that came out differently in versions which look alike.
            None if boxed => {
                edit == Edit::First('!'.into())
                    || !matches!(edit, Edit::First(_) | Edit::RowBreak | Edit::NewWords)
            }
            None => known || !edit.needs_proof(),
            Some(record) if record.bad == 0 => true,
            Some(record) => record.streak >= RETRY.saturating_mul(record.bad),
        }
    }
}

/// The last character of a prompt that ends in one. Only these are ever
/// trusted again without a fresh echo; `Password:` or a name never is.
fn sigil(text: &str) -> Option<char> {
    let last = text.trim_end().chars().next_back()?;
    matches!(
        last,
        '$' | '%' | '#' | '>' | '❯' | '›' | '»' | 'λ' | '➜' | '→' | '▶' | '⟩'
    )
    .then_some(last)
}

/// Programs that ask for secrets: their prompts are never trusted from
/// memory, whatever they look like.
pub(crate) fn asks_secrets(program: &str) -> bool {
    let name = program.rsplit('/').next().unwrap_or(program);
    [
        // keep-sorted start
        "cryptsetup",
        "doas",
        "git",
        "gpg",
        "kinit",
        "login",
        "mysql",
        "openssl",
        "passwd",
        "pinentry",
        "psql",
        "scp",
        "sftp",
        "ssh",
        "su",
        "sudo",
        // keep-sorted end
    ]
    .iter()
    .any(|known| name == *known || name.strip_prefix(known).is_some_and(|r| r.starts_with('-')))
}

/// Whether the program passes the keys on to a shell elsewhere. It asks for a
/// password itself, and so may what runs at the other end.
pub(crate) fn carries(program: &str) -> bool {
    matches!(
        program.rsplit('/').next().unwrap_or(program),
        "docker" | "kubectl" | "mosh" | "mosh-client" | "podman" | "ssh"
    )
}

/// Names the place where text is typed, so that what was learned there
/// applies the next time it is seen. `trusted` is false where only a fresh
/// echo may prove that typing shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Prompt {
    pub(crate) id: u64,
    pub(crate) trusted: bool,
    /// Set where the rules of `trust.rs` decide instead of `trusted`.
    pub(crate) trust: Option<Trust>,
}

/// `modes` are the hint's terminal modes: a shell's own prompt and a command
/// that prints the same text and reads without echo differ in them.
pub(crate) fn prompt(
    grid: &Grid,
    line: &Line,
    modes: (Option<bool>, Option<bool>),
    shape: u8,
) -> Prompt {
    let mut hasher = DefaultHasher::new();
    modes.hash(&mut hasher);
    if insert_mode(grid, grid.caret.map_or(0, |caret| caret.y)) {
        "insert".hash(&mut hasher);
        return Prompt {
            id: hasher.finish(),
            trusted: true,
            trust: None,
        };
    }
    let text: String = line
        .glyphs
        .iter()
        .take(line.floor)
        .map(|glyph| glyph.sym.as_str())
        .collect();
    let end = sigil(&text);
    match end {
        Some(end) => {
            end.hash(&mut hasher);
            text.ends_with(' ').hash(&mut hasher);
        }
        None => {
            text.hash(&mut hasher);
            shape.hash(&mut hasher);
        }
    }
    Prompt {
        id: hasher.finish(),
        // Any program may ask with these characters, and for a secret next.
        trusted: false,
        trust: None,
    }
}

/// Vim's own mode line, on one of the last two rows.
pub(crate) fn insert_mode(grid: &Grid, caret: u16) -> bool {
    (grid.rows.saturating_sub(2).max(caret + 1)..grid.rows).any(|y| {
        let text = grid.row_text(y);
        let text = text.trim_start();
        text.starts_with("-- INSERT")
    })
}

/// The kind of a named key for a line editor, if it has one.
pub(crate) fn named(named: Named, inside: bool) -> Option<Edit> {
    Some(match named {
        Named::Backspace if inside => Edit::BackspaceInside,
        Named::Backspace => Edit::Backspace,
        Named::Delete => Edit::Delete,
        Named::Left => Edit::MoveLeft,
        Named::Right => Edit::MoveRight,
        Named::Home => Edit::Home,
        Named::End => Edit::End,
        _ => return None,
    })
}

/// Whether `key` leaves the line for good: what follows is a new prompt.
pub(crate) fn leaves_line(key: &Key) -> bool {
    match key {
        Key::Named(Named::Enter | Named::Esc, _) => true,
        Key::Chord(c, mods) => mods.ctrl && matches!(c, 'c' | 'd' | 'j' | 'm' | 'z'),
        _ => false,
    }
}
