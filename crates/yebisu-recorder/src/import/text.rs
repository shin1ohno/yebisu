//! From the text of a record to lines: cut into pieces, freed of terminal
//! sequences, masked, split.
//!
//! The order matters. Colours go first because one inside a secret hides it
//! from the rules, and a piece is masked whole before it is split because a key
//! block spans lines.

use super::json::Text;
use std::borrow::Cow;

/// What one call of the masking rules gets, when lines allow it.
pub(super) const PIECE: usize = 64 << 10;
/// The most it gets. The rules replace a text of a million characters whole.
pub(super) const MAX_PIECE: usize = 900 << 10;
/// Bytes of one line. A longer one goes on in the next.
pub(super) const MAX_LINE: usize = 8 << 10;
/// How far back a line without a break is searched for a place to cut it.
const CUT_BACK: usize = 4 << 10;

/// Calls `take` with `prefix` and `text` in pieces that end at a line's end
/// and never inside a private key block that a piece can hold.
pub(super) fn each_piece(prefix: &str, mut text: Text<'_>, mut take: impl FnMut(&str)) {
    let mut held = prefix.to_owned();
    let mut goal = PIECE.max(held.len() + 1);
    while text.fill(&mut held, goal) {
        let cut = match line_cut(&held) {
            Some(cut) => cut,
            None if goal < MAX_PIECE => {
                goal = (goal * 2).min(MAX_PIECE);
                continue;
            }
            None => forced_cut(&held),
        };
        take(&held[..cut]);
        held.drain(..cut);
        goal = (held.len() + PIECE).min(MAX_PIECE);
    }
    if !held.is_empty() {
        take(&held);
    }
}

/// After the last whole line, or before a key block that is still open there.
pub(super) fn line_cut(held: &str) -> Option<usize> {
    let cut = held.rfind('\n')? + 1;
    let whole = &held[..cut];
    let Some(begin) = whole.rfind("-----BEGIN ") else {
        return Some(cut);
    };
    let open = whole[begin..].contains("PRIVATE KEY") && !whole[begin..].contains("-----END ");
    if !open {
        return Some(cut);
    }
    whole[..begin].rfind('\n').map(|end| end + 1)
}

/// Inside a line that is too long for one piece: where no word is cut, if
/// there is such a place near the end.
fn forced_cut(held: &str) -> usize {
    let near = held.floor_char_boundary(held.len().saturating_sub(CUT_BACK));
    held[near..]
        .rfind([' ', '\t', ',', ';', '}', ']'])
        .map_or(held.len(), |at| near + at + 1)
}

/// `text` as it reads: without the sequences that colour it or move a cursor,
/// without control characters, a struck-over character once.
pub(super) fn readable(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_control) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(is_control) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let mut chars = rest.chars();
        let control = chars.next();
        let after = chars.as_str();
        rest = match control {
            Some('\u{1b}') => after_escape(after),
            Some('\u{9b}') => after_csi(after),
            Some('\u{8}') => {
                out.pop();
                after
            }
            _ => after,
        };
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn is_control(c: char) -> bool {
    c.is_control() && !matches!(c, '\n' | '\r' | '\t')
}

/// What follows an escape sequence whose ESC is already read. A sequence that
/// is not finished on its line loses only its introducer.
fn after_escape(rest: &str) -> &str {
    let mut chars = rest.chars();
    match chars.next() {
        Some('[') => after_csi(chars.as_str()),
        Some(']' | 'P' | 'X' | '^' | '_') => {
            let body = chars.as_str();
            let line = body.find(['\n', '\r']).unwrap_or(body.len());
            match body[..line].find(['\u{7}', '\u{1b}', '\u{9c}']) {
                None => body,
                Some(end) => {
                    let tail = &body[end..];
                    let ended = tail
                        .strip_prefix("\u{1b}\\")
                        .or_else(|| tail.strip_prefix('\u{7}'))
                        .or_else(|| tail.strip_prefix('\u{9c}'));
                    // Another ESC starts a sequence of its own.
                    ended.unwrap_or(tail)
                }
            }
        }
        // Character sets and the like: intermediates, then one final byte.
        Some(' '..='/') => {
            let tail = rest.trim_start_matches(|c| matches!(c, ' '..='/'));
            tail.strip_prefix(|c| matches!(c, '0'..='~'))
                .unwrap_or(tail)
        }
        Some('0'..='~') => chars.as_str(),
        _ => rest,
    }
}

fn after_csi(rest: &str) -> &str {
    let tail = rest.trim_start_matches(|c| matches!(c, ' '..='?'));
    tail.strip_prefix(|c| matches!(c, '@'..='~'))
        .unwrap_or(tail)
}

/// Splits the pieces of one text into the lines that show something.
#[derive(Debug, Default)]
pub(super) struct Rows {
    /// The next line does not stand directly below the last one.
    apart: bool,
}

impl Rows {
    /// Calls `take` with every line and whether it goes on from the one before:
    /// it stood directly below, or was cut from it for its length. A carriage
    /// return starts a line too, because what a progress bar showed before it
    /// was drawn over was on the screen; but not below.
    pub(super) fn each(&mut self, text: &str, mut take: impl FnMut(&str, bool)) {
        for line in text.strip_suffix('\n').unwrap_or(text).split('\n') {
            let mut is_blank = true;
            for shown in line.split('\r') {
                let mut rest = shown.trim_end();
                self.apart |= !is_blank;
                while !rest.is_empty() {
                    is_blank = false;
                    let cut = rest.floor_char_boundary(MAX_LINE);
                    let (now, later) = rest.split_at(cut);
                    take(now, !std::mem::take(&mut self.apart));
                    rest = later;
                }
            }
            self.apart = is_blank;
        }
    }
}

/// One line of at most `limit` characters, for a title or a fact.
pub(super) fn clip(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut left = limit;
    for word in text.split_whitespace() {
        if left == 0 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
            left -= 1;
        }
        let end = word
            .char_indices()
            .nth(left)
            .map_or(word.len(), |(at, _)| at);
        out.push_str(&word[..end]);
        left -= word[..end].chars().count();
    }
    out.truncate(out.trim_end().len());
    out
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
