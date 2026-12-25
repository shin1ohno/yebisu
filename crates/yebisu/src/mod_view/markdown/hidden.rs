//! Characters a mod's text may not carry unseen: a control character that
//! would reach the clipboard with a selection, and the marks that make the
//! words around them, such as an address or a line of code, read in another
//! order than they are.
use std::borrow::Cow;

/// What stands for one. Like each of them it is one UTF-16 unit, so the
/// mod's highlights stay in place.
const SIGN: char = '\u{fffd}';

pub(super) fn hides(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `text` with a sign in place of each of them. A carriage return alone ends
/// a line, as in CommonMark.
pub(super) fn shown(text: &str) -> Cow<'_, str> {
    if !text.contains(|c| c == '\r' || hides(c)) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        out.push(match c {
            '\r' if rest.peek() != Some(&'\n') => '\n',
            c if hides(c) => SIGN,
            c => c,
        });
    }
    out.into()
}
