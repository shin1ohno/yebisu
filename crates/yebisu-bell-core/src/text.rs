//! Untrusted text. Everything an agent or a terminal says passes through
//! [`clean`] before it can reach a device, and [`cut`] before it can fill a push.

/// Shown in place of a character that could hide or reorder text.
pub const REPLACEMENT: char = '\u{fffd}';
const ELLIPSIS: &str = " … ";
/// Blanks in a row that are still layout: ten levels of indentation.
const MAX_GAP: usize = 40;
/// Line feeds within one gap: three empty lines.
const MAX_GAP_LINES: usize = 4;
/// Lines a phone shows of one text without scrolling. An estimate, not
/// measured on a device; a full card body without line feeds takes fewer.
const MAX_LINES: usize = 30;

/// Characters that are invisible, or that change how others are drawn. The
/// variation selectors `U+FE00..=U+FE0F` are left alone: common emoji end in
/// one, and it can neither hide nor reorder a word.
fn deceptive(character: char) -> bool {
    matches!(character,
        '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
        | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// Whether `character` may be shown as it is; a line feed is the caller's choice.
pub fn is_plain(character: char) -> bool {
    !character.is_control() && !deceptive(character)
}

/// Makes text safe to show: tabs become spaces, line endings become `\n`, and
/// anything invisible or reordering becomes a visible replacement.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(character) = rest.next() {
        match character {
            '\r' => {
                if rest.peek() == Some(&'\n') {
                    rest.next();
                }
                out.push('\n');
            }
            '\n' => out.push('\n'),
            '\t' => out.push_str("    "),
            other if is_plain(other) => out.push(other),
            _ => out.push(REPLACEMENT),
        }
    }
    out
}

/// [`clean`], on one line.
pub fn clean_line(text: &str) -> String {
    let cleaned = clean(text);
    let mut out = String::with_capacity(cleaned.len());
    for word in cleaned.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn floor(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

/// Shortens `text` to at most `limit` bytes and says whether it did. The start
/// and the end stay, because the end of a command is where a danger hides.
pub fn cut(text: &str, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text.to_owned(), false);
    }
    let Some(room) = limit.checked_sub(ELLIPSIS.len()) else {
        return (text[..floor(text, limit)].to_owned(), true);
    };
    let tail = room / 3;
    let head = floor(text, room - tail);
    let tail = ceil(text, text.len() - tail);
    (
        format!("{}{ELLIPSIS}{}", &text[..head], &text[tail..]),
        true,
    )
}

/// Whether the end of `text` can be out of sight although nothing was cut:
/// behind a gap that looks like the end, or below too many short lines. What
/// fills the lines does not matter, because `#` hides as well as nothing does.
pub fn hides_its_end(text: &str) -> bool {
    let (mut gap, mut gap_lines, mut lines) = (0, 0, 1);
    text.chars().any(|character| {
        let feeds = usize::from(character == '\n');
        lines += feeds;
        if is_blank(character) {
            gap += 1;
            gap_lines += feeds;
        } else {
            (gap, gap_lines) = (0, 0);
        }
        gap > MAX_GAP || gap_lines > MAX_GAP_LINES || lines > MAX_LINES
    })
}

/// Draws nothing. Unicode does not count the empty Braille pattern as a space,
/// and a variation selector between two spaces must not split a gap.
fn is_blank(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\u{2800}' | '\u{fe00}'..='\u{fe0f}')
}

/// The start of `text` in at most `limit` bytes, with a mark when more follows.
/// For a preview only: unlike [`cut`] it does not show how the text ends.
pub fn start(text: &str, limit: usize) -> String {
    const MORE: &str = "…";
    if text.len() <= limit {
        return text.to_owned();
    }
    match limit.checked_sub(MORE.len()) {
        Some(room) => format!("{}{MORE}", &text[..floor(text, room)]),
        None => String::new(),
    }
}
