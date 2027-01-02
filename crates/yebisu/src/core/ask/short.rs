//! The answers of permission prompts in words that are the same for every
//! program and every question: "Allow", "Always allow", "Deny".
//!
//! An answer has a short word only when it is one of the known ones, letter
//! by letter; what makes it wider than its word stays beside it as its scope.
use super::Choice;

/// An answer as its button says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Short {
    pub(crate) word: &'static str,
    /// What the word does not say: for what, where, how long.
    pub(crate) scope: String,
}

/// The program's words, the word on the button and the scope. A `*` is any
/// text and stands in the scope as it is.
#[rustfmt::skip]
const KNOWN: &[(&str, &str, &str)] = &[
    // Claude Code
    ("Yes", "Allow", ""),
    ("Yes, and don't ask again for: *", "Always allow", "*"),
    ("Yes, and don't ask again for commands that start with `*`", "Always allow", "* …"),
    ("Yes, and don't ask again for this command in this session", "Always allow", "this command, this session"),
    ("Yes, and don't ask again for these files", "Always allow", "these files"),
    ("Yes, and don't ask again for *", "Always allow", "*"),
    ("Yes, and always allow access to *", "Always allow", "access to *"),
    ("Yes, and allow access to *", "Always allow", "access to *"),
    ("Yes, allow reading from *", "Always allow", "reading from *"),
    ("Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session",
        "Allow all edits", "and common file commands, this session"),
    ("Yes, and switch to auto mode · auto mode handles these prompts for you", "Auto mode", "handles these prompts for you"),
    ("No", "Deny", ""),
    ("No, and tell Claude what to do differently", "Deny", ""),
    // Codex
    ("Yes, proceed", "Allow", ""),
    ("Yes, just this once", "Allow", ""),
    ("Yes, and allow this host for this conversation", "Always allow", "this host, this conversation"),
    ("Yes, and allow this host in the future", "Always allow", "this host, also in the future"),
    ("No, and block this host in the future", "Always deny", "this host, also in the future"),
    ("No, and tell Codex what to do differently", "Deny", ""),
    ("No, continue without running it", "Deny", "goes on without it"),
    // Gemini CLI
    ("Allow once", "Allow", ""),
    ("Allow for this session", "Always allow", "this session"),
    ("Allow this command for all future sessions", "Always allow", "this command, all future sessions"),
    ("Allow for this file in all future sessions", "Always allow", "this file, all future sessions"),
    ("Modify with external editor", "Edit first", "in an external editor"),
    ("No, suggest changes", "Deny", ""),
];

/// Drops the key a program names after an answer: `Yes, proceed (y)`.
pub(crate) fn without_hint(label: &str) -> &str {
    let Some((words, key)) = label
        .strip_suffix(')')
        .and_then(|label| label.rsplit_once(" ("))
    else {
        return label;
    };
    let chord = key.contains('+') && !key.contains(' ');
    if chord || key.chars().count() <= 1 || matches!(key, "esc" | "enter" | "tab") {
        words.trim_end()
    } else {
        label
    }
}

/// What stands for the `*` of `pattern` in `label`.
fn fits<'a>(label: &'a str, pattern: &str) -> Option<&'a str> {
    let (start, end) = pattern.split_once('*').unwrap_or((pattern, ""));
    let mut rest = label.chars();
    let known = start.chars().all(|c| comes(c, || rest.next()))
        && end.chars().rev().all(|c| comes(c, || rest.next_back()));
    let rest = rest.as_str().trim();
    (known && rest.is_empty() != pattern.contains('*')).then_some(rest)
}

/// Whether `wanted` is what `next` gives. A line end in a label is where its
/// terminal broke it: a space stood there or nothing.
fn comes(wanted: char, mut next: impl FnMut() -> Option<char>) -> bool {
    loop {
        match next() {
            Some('\n') if wanted == ' ' => return true,
            Some('\n') => {}
            c => return c == Some(wanted),
        }
    }
}

impl Choice {
    /// This answer in short, when it is one the known programs give.
    pub(crate) fn short(&self) -> Option<Short> {
        if self.press != super::Press::Key || !self.detail.is_empty() {
            return None;
        }
        let label = without_hint(&self.label).replace('’', "'");
        KNOWN.iter().find_map(|(pattern, word, scope)| {
            let rest = fits(&label, pattern)?;
            let scope = scope.replacen('*', rest, 1);
            Some(Short { word, scope })
        })
    }
}

#[cfg(test)]
#[path = "short_tests.rs"]
mod tests;
