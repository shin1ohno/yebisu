//! What a remote command printed, shortened for one line of the screen. It
//! is untrusted text (AGENTS.md): escape sequences, controls and the marks
//! that reorder text are dropped, and only the end is kept.

/// The most characters shown.
const LIMIT: usize = 160;

/// The end of `bytes` as one plain line; empty when nothing is left.
pub(crate) fn excerpt(bytes: &[u8]) -> String {
    // Enough for LIMIT characters, however they are encoded or spaced.
    let tail = &bytes[bytes.len().saturating_sub(LIMIT * 32)..];
    // wsl.exe writes UTF-16: without its NULs that is plain text again.
    let tail: Vec<u8> = tail.iter().copied().filter(|byte| *byte != 0).collect();
    let text = String::from_utf8_lossy(&tail);
    let mut plain = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\u{1b}' => skip_escape(&mut chars),
            ch if ch.is_whitespace() => plain.push(' '),
            ch if ch.is_control() || reorders(ch) || ch == '\u{fffd}' => {}
            ch => plain.push(ch),
        }
    }
    let line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = line.chars().count();
    if count <= LIMIT {
        return line;
    }
    let kept: String = line.chars().skip(count - LIMIT + 1).collect();
    format!("…{kept}")
}

/// Drops the rest of an escape sequence: CSI to its final byte, OSC to its
/// end, any other the one character after ESC.
fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('[') => while chars.next().is_some_and(|ch| !('@'..='~').contains(&ch)) {},
        Some(']') => {
            while let Some(ch) = chars.next() {
                if ch == '\u{7}' || (ch == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                    break;
                }
            }
        }
        _ => {}
    }
}

/// Invisible marks that reorder or hide text.
fn reorders(ch: char) -> bool {
    matches!(ch, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// `c` where a person has to see every character, after `before`: itself, or
/// a sign for a control character or one that hides or reorders text.
pub(crate) fn seen(c: char, before: Option<char>) -> char {
    if matches!(c, JOINER | TEXT_LOOK | EMOJI_LOOK) {
        let changes = before.is_some_and(|before| changes(c, before));
        return if changes { c } else { '\u{fffd}' };
    }
    visible(c)
}

const JOINER: char = '\u{200d}';
/// They choose how the emoji before them looks.
const TEXT_LOOK: char = '\u{fe0e}';
const EMOJI_LOOK: char = '\u{fe0f}';

/// Whether `mark` can change what is drawn after `before`. It builds emoji and
/// Indic text; after ASCII it only makes two different names look alike, and
/// a run of marks can carry a hidden text.
fn changes(mark: char, before: char) -> bool {
    match before {
        JOINER | TEXT_LOOK | '\u{fffd}' => false,
        // As in the rainbow flag.
        EMOJI_LOOK => mark == JOINER,
        // The keycaps.
        '0'..='9' | '#' | '*' => mark != JOINER,
        before => !before.is_ascii() && !before.is_whitespace(),
    }
}

fn visible(c: char) -> char {
    match c {
        '\0'..='\x1f' => char::from_u32(0x2400 + u32::from(c)).unwrap_or('\u{fffd}'),
        '\x7f' => '\u{2421}',
        // Also the blank Hangul letters, which are valid in names, and the
        // tags and variation selectors that can carry a whole hidden text;
        // `seen` has the last two selectors.
        '\u{80}'..='\u{9f}'
        | '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{115f}'
        | '\u{1160}'
        | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{3164}'
        | '\u{fe00}'..='\u{fe0d}'
        | '\u{feff}'
        | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}'
        | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}' => '\u{fffd}',
        _ => c,
    }
}

/// Characters that draw nothing or reorder what is drawn, so a person would
/// not see all that a text holds. Joiners and variation selectors are part of
/// emoji and scripts, and stay.
pub(crate) fn unseen(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{200b}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

#[cfg(test)]
#[path = "host_text_tests.rs"]
mod tests;
