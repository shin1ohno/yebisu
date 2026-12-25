//! Folded text as it is indexed: with marks where folding dropped the signs `>`
//! and `|`, and with the ends of lines that nothing runs across.
//!
//! The marks are characters that folding always drops, so a folded phrase never
//! contains them.

use crate::normal::{fold, normalize};
use memchr::memchr2;

/// Ends a text: no match crosses it.
pub(super) const END: char = '\n';
/// Folded characters of the unit before that a unit repeats, so that a phrase
/// of one more is found in the unit where it ends.
pub(super) const LEAD: usize = 64;

/// Whether a character of marked text is a mark for a sign.
pub(super) fn is_mark(c: char) -> bool {
    matches!(c, '>' | '|')
}

/// What `c` folds to while signs are kept, if that is a sign (a test asks
/// `normal` about all of Unicode).
fn sign(c: char) -> Option<char> {
    match c {
        '>' | '\u{fe65}' | '\u{ff1e}' => Some('>'),
        '|' | '\u{ff5c}' => Some('|'),
        _ => None,
    }
}

fn has_sign(text: &str) -> bool {
    let is_sign = |c| sign(c).is_some();
    memchr2(b'>', b'|', text.as_bytes()).is_some() || !text.is_ascii() && text.contains(is_sign)
}

/// Folds `text` with its signs marked, and appends it to `out`: of what was
/// dropped between two characters, the first sign and the last. A person may
/// type only a part of a row of them.
pub(super) fn mark(text: &str, out: &mut String) {
    if !has_sign(text) {
        return fold(text, out);
    }
    with_gaps(text, out, |gap, out| {
        let mut signs = gap.chars().filter_map(sign);
        out.extend(signs.next());
        out.extend(signs.next_back());
    });
}

/// Appends `text` as it folds when every sign is kept. `folded` is what it folds
/// to without them.
pub(super) fn keep_signs(text: &str, folded: &str, out: &mut String) {
    if !has_sign(text) {
        return out.push_str(folded);
    }
    with_gaps(text, out, |gap, out| {
        out.extend(gap.chars().filter_map(sign));
    });
}

/// Folds `text`; `mark` says something of all that was dropped between two
/// characters.
fn with_gaps(text: &str, out: &mut String, mark: impl Fn(&str, &mut String)) {
    let normal = normalize(text);
    // Where the character before this one ended in `text`.
    let mut from = 0;
    for (at, c) in normal.text.char_indices() {
        let (start, end) = normal.back.get(at).copied().unwrap_or_default();
        // Characters that came out of one have nothing between them.
        mark(text.get(from..start as usize).unwrap_or_default(), out);
        out.push(c);
        from = end as usize;
    }
    mark(text.get(from..).unwrap_or_default(), out);
}

/// Marked text without its marks for signs.
pub(super) fn unmark(marked: &str, out: &mut String) {
    marked.split(is_mark).for_each(|part| out.push_str(part));
}

/// The last `most` characters of the text at the end of `marked`, with the marks
/// around them: the first and the last between two characters, for any number of
/// rows may hold nothing but signs.
pub(super) fn tail(marked: &str, most: usize) -> String {
    let mut left = most;
    let mut start = marked.len();
    for (at, c) in marked.char_indices().rev() {
        match c {
            END => break,
            c if is_mark(c) => {}
            _ if left == 0 => break,
            _ => left -= 1,
        }
        start = at;
    }
    let mut out = String::new();
    let mut was_mark = false;
    let mut rest = marked[start..].chars().peekable();
    while let Some(c) = rest.next() {
        let is_between = was_mark && rest.peek().copied().is_some_and(is_mark);
        was_mark = is_mark(c);
        if !(was_mark && is_between) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
#[path = "marked_tests.rs"]
mod tests;
