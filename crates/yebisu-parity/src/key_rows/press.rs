//! What a press does. The browser demo runs this for every key; the app
//! runs it for custom keys and keeps its own code for the built-in ones.
//!
//! The caller first drops presses that reach no terminal: under a sheet, in
//! the search field, or without focus.

use super::{
    Chord, Mods, Snippet,
    catalog::{self, Action},
    config::KeyRows,
    custom::CustomAction,
    view::EDIT_ID,
};

/// One thing for the caller to do, in order. Chords are named as a hardware
/// press is: `alt+>` and never `alt+shift+.`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Press and release a key; encode Alt as Alt, whatever Option key is set to.
    Key(Chord),
    /// Replay a chord with Command through the app's own key dispatch.
    CommandChord(Chord),
    /// Type a text as it is.
    Commit(Snippet),
    /// Send a text with line breaks as one paste.
    Paste(Snippet),
    /// Press Return, but only if the text before it was accepted.
    Enter,
    /// Send the host's Herdr prefix.
    Prefix,
    /// Paste the system clipboard.
    SystemPaste,
    /// Hide the software keyboard.
    Hide,
    /// Open the compose sheet.
    Compose,
    /// Open Settings at the key bar.
    EditKeys,
}

/// The result of a press.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Press {
    /// The latch after the press.
    pub latch: Mods,
    /// What to do; empty if the press sends nothing.
    pub effects: Vec<Effect>,
}

impl Press {
    /// Nothing is sent and the latch becomes `latch`.
    fn latched(latch: Mods) -> Self {
        Self {
            latch,
            effects: Vec::new(),
        }
    }

    /// `effects` are done and the latch is spent.
    fn did(effects: impl IntoIterator<Item = Effect>) -> Self {
        Self {
            latch: Mods::NONE,
            effects: effects.into_iter().collect(),
        }
    }
}

/// What a press of item `id` does; `composing` is whether marked text is open.
pub fn press(rows: &KeyRows, id: u32, latch: Mods, composing: bool) -> Press {
    if id == EDIT_ID {
        return Press::did([Effect::EditKeys]);
    }
    if let Some(key) = catalog::by_id(id) {
        return built_in(rows, key.action, latch, composing);
    }
    // A press waits in a queue, so its key can be gone.
    custom(rows, id, latch, composing)
}

fn built_in(rows: &KeyRows, action: Action, latch: Mods, composing: bool) -> Press {
    match action {
        Action::Control => Press::latched(Mods {
            ctrl: !latch.ctrl,
            ..latch
        }),
        Action::Alt => Press::latched(Mods {
            alt: !latch.alt,
            ..latch
        }),
        Action::Shift => Press::latched(Mods {
            shift: !latch.shift,
            ..latch
        }),
        Action::Command => Press::latched(Mods {
            cmd: !latch.cmd,
            ..latch
        }),
        Action::Paste => Press::did([Effect::SystemPaste]),
        Action::Prefix => Press::did([Effect::Prefix]),
        Action::Hide => Press::did([Effect::Hide]),
        Action::Compose => Press::did([Effect::Compose]),
        Action::Key(key) => chord(&Chord::built_in(key, Mods::NONE), latch, composing),
        Action::Chord(key, mods) => chord(&Chord::built_in(key, mods), latch, composing),
        // The catalog's texts are one valid character each.
        Action::Text(typed) => match Snippet::new(typed) {
            Ok(typed) => text(&typed, false, latch, composing),
            Err(_) => Press::latched(latch),
        },
        Action::Custom(id) => custom(rows, id, latch, composing),
    }
}

fn custom(rows: &KeyRows, id: u32, latch: Mods, composing: bool) -> Press {
    match rows.custom(id).map(|key| key.action()) {
        Some(CustomAction::Chord(keys)) => chord(keys, latch, composing),
        Some(CustomAction::Text { text: body, enter }) => text(body, *enter, latch, composing),
        Some(CustomAction::Unknown(_)) | None => Press::latched(latch),
    }
}

fn chord(chord: &Chord, latch: Mods, composing: bool) -> Press {
    let chord = chord.with_latch(latch).pressed();
    if composing && !chord.ends_composition() {
        return Press::latched(latch);
    }
    Press::did([if chord.mods().cmd {
        Effect::CommandChord(chord)
    } else {
        Effect::Key(chord)
    }])
}

fn text(body: &Snippet, enter: bool, latch: Mods, composing: bool) -> Press {
    if composing {
        return Press::latched(latch);
    }
    // One character alone is a key, so a latch applies. A longer snippet is
    // none, so it only spends the latch, as Paste does.
    if let (Some(ch), false) = (body.single(), enter)
        && latch != Mods::NONE
    {
        let key = Chord::for_typed(ch, latch);
        // Shift alone types: a capital, or a US keyboard's other symbol.
        return match key.typed().map(|typed| Snippet::new(&typed)) {
            Some(Ok(typed)) => Press::did([Effect::Commit(typed)]),
            Some(Err(_)) | None => chord(&key, latch, composing),
        };
    }
    let body = if body.has_lines() {
        Effect::Paste(body.clone())
    } else {
        Effect::Commit(body.clone())
    };
    Press::did([body].into_iter().chain(enter.then_some(Effect::Enter)))
}
