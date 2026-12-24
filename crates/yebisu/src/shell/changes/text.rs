//! Host text made safe to draw: no control characters, and none of the
//! invisible ones that reorder or hide text. Code that reads one way and runs
//! another must not look innocent in a review.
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
            // A joiner builds emoji and Indic text; after ASCII it only makes
            // two different names look alike.
            let joins = c == '\u{200d}' && !out.ends_with(|before: char| before.is_ascii());
            out.push(if joins { c } else { visible(c) });
            column += 1;
        }
    }
    out
}

/// A path, a branch or an error on one line.
pub(super) fn line(text: &str) -> String {
    code(text.as_bytes())
}

/// [`line`] for a name in the host's own bytes.
pub(super) fn name(bytes: &[u8]) -> String {
    code(bytes)
}

fn visible(c: char) -> char {
    match c {
        '\0'..='\x1f' => char::from_u32(0x2400 + u32::from(c)).unwrap_or('\u{fffd}'),
        '\x7f' => '\u{2421}',
        // Also the blank Hangul letters, which are valid in names, and the
        // tags and variation selectors that can carry a whole hidden text;
        // the last two selectors choose an emoji's look and stay.
        '\u{80}'..='\u{9f}'
        | '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{115f}'
        | '\u{1160}'
        | '\u{180e}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{3164}'
        | '\u{fe00}'..='\u{fe0d}'
        | '\u{feff}'
        | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e0fff}' => '\u{fffd}',
        _ => c,
    }
}
