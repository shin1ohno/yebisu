//! The name a rename sends: one line, trimmed, at most 160 characters.

use crate::shell::sidebar::model::CAPTION_LIMIT;

/// The most characters (Rust `char`s) a name keeps: what the sidebar shows.
pub(crate) const MAX_CHARS: usize = CAPTION_LIMIT;

/// Control characters and line breaks become spaces, the ends are trimmed,
/// and the name is cut to `MAX_CHARS` characters.
pub(crate) fn normalize_name(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    line.trim().chars().take(MAX_CHARS).collect()
}

/// What Return does with the text in the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Send(String),
    /// Nothing to send: the name is what it was.
    Unchanged,
    /// The name is empty and must not be.
    Refuse,
}

/// Return with `text` in a field that opened with `initial`.
pub(crate) fn decide(initial: &str, text: &str, allows_empty: bool) -> Decision {
    let name = normalize_name(text);
    if name == initial.trim() {
        Decision::Unchanged
    } else if name.is_empty() && !allows_empty {
        Decision::Refuse
    } else {
        Decision::Send(name)
    }
}
