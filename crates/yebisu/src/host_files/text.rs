//! Host text made safe to draw: no control characters and no invisible marks
//! that reorder or hide text, so a name or a line cannot pose as another.

use std::ops::Range;

/// Columns a tab goes to.
const TAB: usize = 4;

/// Marks that draw nothing but reorder, join or hide what is around them.
/// U+200D and U+200C stay: scripts and emoji need them.
fn hidden(ch: char) -> bool {
    matches!(ch,
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
        | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// Letters that draw a blank. In a file they are text (U+2800 is a braille
/// dot pattern without dots); in a name they hide a difference.
fn blank(ch: char) -> bool {
    matches!(
        ch,
        '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}'
    )
}

/// Whether `ch` may not be drawn as it is.
pub(crate) fn unsafe_to_draw(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') || hidden(ch)
}

/// Each character of a line that is drawn, with what it is drawn as.
fn drawn(text: &str) -> impl Iterator<Item = (char, usize)> {
    let mut column = 0;
    text.chars().filter_map(move |ch| {
        let width = match ch {
            '\t' => TAB - column % TAB,
            ch if unsafe_to_draw(ch) => return None,
            _ => 1,
        };
        column += width;
        Some((ch, width))
    })
}

/// One line: tabs become spaces, everything unsafe is dropped, and more than
/// `limit` characters end in "…".
pub(crate) fn line(text: &str, limit: usize) -> String {
    let mut out = String::with_capacity(text.len().min(limit));
    for (count, (ch, width)) in drawn(text).enumerate() {
        if count >= limit {
            out.push('…');
            break;
        }
        if ch == '\t' {
            out.extend(std::iter::repeat_n(' ', width));
        } else {
            out.push(ch);
        }
    }
    out
}

/// The part of `raw` that `range`, bytes of `shown = line(raw, …)`, shows:
/// with its tabs, without what `line` drops, and to its end when `range`
/// reaches the end of `shown`.
pub(crate) fn original(raw: &str, shown: &str, range: Range<usize>) -> String {
    let to_end = range.end >= shown.len();
    let mut at = 0;
    let mut out = String::new();
    for (ch, width) in drawn(raw) {
        if at >= range.start && (to_end || at < range.end) {
            out.push(ch);
        }
        at += if ch == '\t' { width } else { ch.len_utf8() };
    }
    out
}

/// A name for a row or a title: a dropped mark shows as U+FFFD, so two names
/// that differ only in hidden marks do not look the same.
pub(crate) fn name(text: &str) -> String {
    let marked: String = text
        .chars()
        .map(|ch| {
            if unsafe_to_draw(ch) || blank(ch) {
                char::REPLACEMENT_CHARACTER
            } else {
                ch
            }
        })
        .collect();
    line(&marked, 300)
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
