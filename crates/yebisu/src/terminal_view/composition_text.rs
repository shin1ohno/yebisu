//! The text of an uncommitted composition as it is drawn.
use std::borrow::Cow;

/// `text` with every control character and line separator drawn as a space.
/// Voice input and some IMEs mark text that holds line breaks, which GPUI's
/// single-line shaper refuses. Each space has the UTF-8 and UTF-16 length of
/// what it replaces, so offsets into the shaped line are offsets into `text`.
/// Only the drawing changes: the committed text keeps its line breaks.
pub(super) fn drawn(text: &str) -> Cow<'_, str> {
    if !text.contains(breaks_line) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|c| match c {
                c if !breaks_line(c) => c,
                c if c.len_utf8() == 1 => ' ',
                c if c.len_utf8() == 2 => '\u{a0}',
                _ => '\u{2002}',
            })
            .collect(),
    )
}

fn breaks_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}
