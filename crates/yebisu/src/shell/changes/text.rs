//! Host text made safe to draw: no control characters, and none of the
//! invisible ones that reorder or hide text. Code that reads one way and runs
//! another must not look innocent in a review.
use crate::host_text::seen;

/// The longest line drawn, in characters.
pub(super) const MAX_COLUMNS: usize = 400;
const TAB: usize = 4;

/// One line of a file: tabs become spaces, other control characters their
/// visible pictures. Longer lines end in "…".
pub(super) fn code(bytes: &[u8]) -> String {
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    // A character has at most four bytes, so the rest is never shown.
    let shown = &bytes[..bytes.len().min((MAX_COLUMNS + 1) * 4)];
    let mut out = String::with_capacity(shown.len());
    let mut column = 0;
    for c in String::from_utf8_lossy(shown).chars() {
        if column >= MAX_COLUMNS {
            out.push('…');
            break;
        }
        if c == '\t' {
            let width = TAB - column % TAB;
            out.extend(std::iter::repeat_n(' ', width));
            column += width;
        } else {
            out.push(seen(c, out.chars().next_back()));
            column += 1;
        }
    }
    out
}

/// A line of a file for the clipboard, where the drawn one differs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    /// Tabs, blanks and every other character as they are. Only the return of
    /// a Windows line end is left out, which nothing on the screen shows; and
    /// bytes that are no text are U+FFFD here too.
    pub(super) text: String,
    /// The drawn line ends in "…" before this one does.
    pub(super) cut: bool,
    /// It has a character that is drawn as a mark, since it shows nothing by
    /// itself.
    pub(super) hidden: bool,
}

/// What the file has where `drawn`, the [`code`] of `bytes`, is not it.
pub(super) fn source(bytes: &[u8], drawn: &str) -> Option<Source> {
    let text = String::from_utf8_lossy(bytes.strip_suffix(b"\r").unwrap_or(bytes));
    if text == drawn {
        return None;
    }
    let mut before = None;
    let mut hidden = false;
    for c in text.chars() {
        let as_drawn = if c == '\t' { ' ' } else { seen(c, before) };
        hidden |= c != '\t' && as_drawn != c;
        before = Some(as_drawn);
    }
    Some(Source {
        cut: drawn.chars().count() > MAX_COLUMNS && drawn.ends_with('…'),
        hidden,
        text: text.into_owned(),
    })
}

/// A path, a branch or an error on one line.
pub(super) fn line(text: &str) -> String {
    code(text.as_bytes())
}

/// [`line`] for a name in the host's own bytes.
pub(super) fn name(bytes: &[u8]) -> String {
    code(bytes)
}
