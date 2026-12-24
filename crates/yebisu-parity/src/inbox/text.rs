//! Host text as one safe line.
use unicode_segmentation::UnicodeSegmentation;

/// Most characters (grapheme clusters) of a title, a place or a message.
pub const MAX_TEXT: usize = 160;
/// Most bytes read from a text.
const MAX_BYTES: usize = 4096;
/// Most bytes of one character; the longest emoji need about 40. A letter
/// with hundreds of accents would paint over other rows.
const MAX_CLUSTER: usize = 64;

/// `text` on one line: control characters and runs of spaces become one
/// space, invisible direction marks go, and a long text ends with "…".
pub(super) fn one_line(text: &str) -> String {
    let head = &text[..text.floor_char_boundary(MAX_BYTES)];
    let mut line = String::new();
    let mut gap = false;
    for c in head.chars() {
        if c == ' ' || c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            gap = true;
        } else if !hidden(c) {
            if gap && !line.is_empty() {
                line.push(' ');
            }
            gap = false;
            line.push(c);
        }
    }
    let mut clusters = line.graphemes(true).map(|cluster| {
        if cluster.len() > MAX_CLUSTER {
            "\u{fffd}"
        } else {
            cluster
        }
    });
    let mut kept: Vec<&str> = clusters.by_ref().take(MAX_TEXT).collect();
    if head.len() < text.len() || clusters.next().is_some() {
        kept.truncate(MAX_TEXT - 1);
        kept.push("…");
    }
    kept.concat()
}

/// Marks that draw nothing but can reorder or hide what is around them. The
/// joiners stay: emoji and several scripts need them.
fn hidden(c: char) -> bool {
    matches!(
        c,
        '\u{061c}'
            | '\u{200b}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
    )
}
