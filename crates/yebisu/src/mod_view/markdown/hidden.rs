//! Characters a mod's text may not carry unseen: a control character that
//! would reach the clipboard with a selection, the marks that make the words
//! around them, such as an address or a line of code, read in another order
//! than they are, and those without a width, which can carry a hidden text.
//! Which they are is one rule for all untrusted text (`host_text::seen`).
use crate::host_text::seen;
use std::borrow::Cow;

/// What stands for one, once for each of its UTF-16 units, so the mod's
/// highlights stay in place.
pub(super) const SIGN: char = '\u{fffd}';
/// Before the first character: a joiner there joins nothing, and the text can
/// be drawn right after another one.
const START: char = '\n';

/// Whether `c` is not seen after `before`, the last character of the text so
/// far.
pub(super) fn hides(c: char, before: Option<char>) -> bool {
    !matches!(c, '\n' | '\t' | '\r') && seen(c, before.or(Some(START))) != c
}

/// `text` with a sign in place of each of them. A carriage return alone ends
/// a line, as in CommonMark.
pub(in crate::mod_view) fn shown(text: &str) -> Cow<'_, str> {
    if !text.contains(|c| c == '\r' || hides(c, None)) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\r' if rest.peek() != Some(&'\n') => out.push('\n'),
            c if hides(c, out.chars().next_back()) => {
                out.extend(std::iter::repeat_n(SIGN, c.len_utf16()));
            }
            c => out.push(c),
        }
    }
    out.into()
}

/// `text` on one line without them, at most `limit` characters.
pub(in crate::mod_view) fn plain(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in text.chars() {
        if c.is_control() || hides(c, out.chars().next_back()) {
            continue;
        }
        if count == limit {
            out.pop();
            out.push('…');
            break;
        }
        out.push(c);
        count += 1;
    }
    out
}
