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
