//! Custom keys: a chord or a snippet with a label. Snippets can be private,
//! so no `Debug` output here has their text.

use super::{
    Chord,
    chord::breaks_a_label,
    config::{CUSTOM_END, CUSTOM_FIRST, Extra},
};
use crate::{Error, Result};
use serde_json::Value;
use std::fmt;
use unicode_width::UnicodeWidthStr as _;

const LABEL: &str = "the key label";
const NAME: &str = "the key name";
const TEXT: &str = "the key text";
/// What fits on a key.
const LABEL_CELLS: usize = 8;
/// Bounds the marks and joiners in a label, which take no cell.
const LABEL_BYTES: usize = 128;
const NAME_BYTES: usize = 256;
const TEXT_BYTES: usize = 4096;

/// The text of a snippet, checked; its `Debug` output has only the length.
#[derive(Clone, PartialEq, Eq)]
pub struct Snippet(String);

impl Snippet {
    /// Checks `text`: line breaks become `\n`; other controls but tab are refused.
    pub fn new(text: &str) -> Result<Self> {
        let too_large = Error::TooLarge {
            what: TEXT,
            limit: TEXT_BYTES,
        };
        // Each CRLF becomes one byte, so twice the limit can still fit.
        if text.len() > 2 * TEXT_BYTES {
            return Err(too_large);
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.len() > TEXT_BYTES {
            return Err(too_large);
        }
        if text.is_empty()
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return Err(Error::Invalid(TEXT));
        }
        Ok(Self(text))
    }

    /// The text to send.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The text's only character, if it is one and no tab or line break.
    pub(super) fn single(&self) -> Option<char> {
        let mut chars = self.0.chars();
        match (chars.next(), chars.next()) {
            (Some(ch), None) if !ch.is_control() => Some(ch),
            _ => None,
        }
    }

    /// Whether the text has a line break, which only a paste keeps harmless.
    pub(super) fn has_lines(&self) -> bool {
        self.0.contains('\n')
    }
}

impl fmt::Debug for Snippet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Snippet({} bytes)", self.0.len())
    }
}

/// What a person typed in the key editor for what a key sends.
#[derive(Clone, PartialEq, Eq)]
pub enum Sends {
    /// A chord's spelling.
    Chord(String),
    /// A text, and whether Return is pressed after it.
    Text {
        /// The text as it was typed or pasted.
        text: String,
        /// Whether Return is pressed after the text.
        enter: bool,
    },
}

impl fmt::Debug for Sends {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Chord(chord) => write!(f, "Chord({} bytes)", chord.len()),
            Self::Text { text, enter } => {
                write!(f, "Text({} bytes, enter: {enter})", text.len())
            }
        }
    }
}

/// A custom key as the key editor has it, not checked yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// The label; a blank one is made from a chord.
    pub label: String,
    /// What VoiceOver says; a blank one is made from the chord or the label.
    pub name: String,
    /// What the key sends.
    pub sends: Sends,
}

/// The stored form of a key that this build cannot use, written back as it is.
#[derive(Clone, PartialEq, Eq)]
pub struct Hidden(pub(super) Value);

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Hidden")
    }
}

/// What a custom key sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomAction {
    /// One key with modifiers.
    Chord(Chord),
    /// A text, then Return if `enter`.
    Text {
        /// The text.
        text: Snippet,
        /// Whether Return is pressed after the text.
        enter: bool,
    },
    /// An action of a later build: the key is not shown and does nothing.
    Unknown(Hidden),
}

/// One custom key; only `KeyRows::apply` and `decode` make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomKey {
    id: u32,
    label: String,
    name: String,
    action: CustomAction,
    /// The fields of a later build.
    pub(super) extra: Extra,
}

impl CustomKey {
    /// A checked key with `id`. Shift with a letter is typing, so it becomes text.
    pub(super) fn new(id: u32, draft: &Draft, extra: Extra) -> Result<Self> {
        let (action, label, name) = match &draft.sends {
            Sends::Chord(spelling) => {
                let chord = Chord::parse(spelling)?;
                match chord.typed() {
                    None => {
                        let (label, name) = (chord.label(), chord.spoken());
                        (CustomAction::Chord(chord), label, name)
                    }
                    Some(text) => {
                        let (label, name) = if text == " " {
                            (chord.label(), chord.spoken())
                        } else {
                            (text.clone(), String::new())
                        };
                        let text = Snippet::new(&text)?;
                        (CustomAction::Text { text, enter: false }, label, name)
                    }
                }
            }
            Sends::Text { text, enter } => {
                let text = Snippet::new(text)?;
                let enter = *enter;
                // A blank label is refused: the text itself can be private.
                (
                    CustomAction::Text { text, enter },
                    String::new(),
                    String::new(),
                )
            }
        };
        let label = checked_label(first_not_blank(&draft.label, &label))?;
        let name = first_not_blank(&draft.name, first_not_blank(&name, label));
        let name = checked_name(name)?;
        Ok(Self {
            id,
            label: label.to_owned(),
            name: name.to_owned(),
            action,
            extra,
        })
    }

    /// A key that this build cannot use.
    pub(super) fn hidden(id: u32, value: Value) -> Self {
        Self {
            id,
            label: String::new(),
            name: String::new(),
            action: CustomAction::Unknown(Hidden(value)),
            extra: Extra::default(),
        }
    }

    /// The item id, which is never used again after the key is deleted.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The label, at most eight cells.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// What VoiceOver says for the key.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the key sends.
    pub fn action(&self) -> &CustomAction {
        &self.action
    }

    /// Whether this build can show and press the key.
    pub fn is_usable(&self) -> bool {
        !matches!(self.action, CustomAction::Unknown(_))
    }

    /// The key as the editor opens it; `None` if this build cannot use it.
    pub fn draft(&self) -> Option<Draft> {
        let sends = match &self.action {
            CustomAction::Chord(chord) => Sends::Chord(chord.canonical()),
            CustomAction::Text { text, enter } => Sends::Text {
                text: text.as_str().to_owned(),
                enter: *enter,
            },
            CustomAction::Unknown(_) => return None,
        };
        Some(Draft {
            label: self.label.clone(),
            name: self.name.clone(),
            sends,
        })
    }
}

/// Whether `id` can be a custom key's id.
pub(super) fn is_custom_id(id: u32) -> bool {
    (CUSTOM_FIRST..CUSTOM_END).contains(&id)
}

fn first_not_blank<'a>(text: &'a str, fallback: &'a str) -> &'a str {
    let text = text.trim();
    if text.is_empty() { fallback } else { text }
}

fn checked_label(label: &str) -> Result<&str> {
    let too_large = Error::TooLarge {
        what: LABEL,
        limit: LABEL_CELLS,
    };
    if label.len() > LABEL_BYTES {
        return Err(too_large);
    }
    if label.chars().any(breaks_a_label) || label.width() == 0 {
        return Err(Error::Invalid(LABEL));
    }
    if label.width() > LABEL_CELLS {
        return Err(too_large);
    }
    Ok(label)
}

fn checked_name(name: &str) -> Result<&str> {
    if name.len() > NAME_BYTES {
        return Err(Error::TooLarge {
            what: NAME,
            limit: NAME_BYTES,
        });
    }
    if name.chars().any(breaks_a_label) {
        return Err(Error::Invalid(NAME));
    }
    Ok(name)
}
