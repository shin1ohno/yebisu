//! Untrusted text made safe to draw. In commands and paths only characters
//! that look like what they are pass (an allowlist); in prose and diffs the
//! characters that hide, reorder or overwrite others are written out. Each
//! one written out is counted, so the card can say so and ask for a second
//! step.

/// More spaces than this inside a line of a command are written as a count,
/// and more than `CODE_INDENT` at its start.
const CODE_GAP: usize = 8;
const CODE_INDENT: usize = 64;
/// The same for prose and diffs, whose lines are often lined up.
const PROSE_GAP: usize = 64;
const PROSE_INDENT: usize = 256;
/// Drawn for a tab in prose and diffs.
const TAB: &str = "⇥   ";

/// Text to draw and how many characters in it were hidden ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Clean {
    pub(crate) text: String,
    pub(crate) marks: usize,
}

/// How a text is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Sentences and diffs: hidden characters are written out.
    Prose,
    /// Commands and paths: everything but the allowlist is written out.
    Code,
}

/// `text` with line breaks kept.
pub(crate) fn clean(text: &str, kind: Kind) -> Clean {
    let mut out = Clean {
        text: String::with_capacity(text.len()),
        marks: 0,
    };
    let mut spaces = 0usize;
    let mut line_start = true;
    let mut previous = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == ' ' {
            spaces += 1;
            previous = Some(ch);
            continue;
        }
        if ch == '\n' {
            escaped_spaces(&mut out, &mut spaces, kind);
        }
        flush_spaces(&mut out, &mut spaces, line_start, kind);
        line_start = ch == '\n';
        let next = chars.peek().copied();
        let plain = match kind {
            Kind::Code => allowed(ch),
            Kind::Prose => !hidden(ch, previous, next),
        };
        match ch {
            '\n' => out.text.push('\n'),
            // A Windows line end is a line end, in a file's text.
            '\r' if kind == Kind::Prose && next == Some('\n') => {}
            '\t' if kind == Kind::Prose => out.text.push_str(TAB),
            _ if plain => out.text.push(ch),
            _ => {
                out.text.push_str(&format!("<U+{:04X}>", u32::from(ch)));
                out.marks += 1;
            }
        }
        previous = Some(ch);
    }
    escaped_spaces(&mut out, &mut spaces, kind);
    flush_spaces(&mut out, &mut spaces, line_start, kind);
    out
}

/// Spaces between a backslash and the end of its line are written out: the
/// backslash then escapes a space and the command ends there, while it looks
/// as if it went on.
fn escaped_spaces(out: &mut Clean, spaces: &mut usize, kind: Kind) {
    if kind == Kind::Code && *spaces > 0 && out.text.ends_with('\\') {
        out.text.push_str(&"<U+0020>".repeat((*spaces).min(8)));
        out.marks += 1;
        *spaces = 0;
    }
}

/// `text` on one line, at most `limit` characters, for names and headers.
pub(crate) fn line(text: &str, limit: usize) -> Clean {
    let mut clean = clean(text, Kind::Prose);
    clean.text = clean.text.replace('\n', " ").trim().to_owned();
    if clean.text.chars().count() > limit {
        clean.text = clean.text.chars().take(limit.saturating_sub(1)).collect();
        clean.text.push('…');
    }
    clean
}

fn flush_spaces(out: &mut Clean, spaces: &mut usize, line_start: bool, kind: Kind) {
    let limit = match (kind, line_start) {
        (Kind::Code, true) => CODE_INDENT,
        (Kind::Code, false) => CODE_GAP,
        (Kind::Prose, true) => PROSE_INDENT,
        (Kind::Prose, false) => PROSE_GAP,
    };
    if *spaces > limit {
        out.text.push_str(&format!(" <{spaces} spaces> "));
        out.marks += 1;
    } else {
        out.text.extend(std::iter::repeat_n(' ', *spaces));
    }
    *spaces = 0;
}

/// Drawn as it is in a command or path (docs/answer-deck.md, "Card"): ASCII,
/// kana, CJK ideographs, Japanese punctuation and the full- and half-width
/// forms. The ideographic space is no space to a shell, so it is not here.
fn allowed(ch: char) -> bool {
    matches!(ch,
        ' '..='~'
        | '\u{3001}'..='\u{3003}'
        | '\u{3005}'..='\u{3011}'
        | '\u{3013}'..='\u{301f}'
        | '\u{3041}'..='\u{3096}'
        | '\u{309b}'..='\u{30ff}'
        | '\u{31f0}'..='\u{31ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff01}'..='\u{ff9f}'
        | '\u{ffa1}'..='\u{ffbe}'
        | '\u{ffe0}'..='\u{ffe6}'
        | '\u{20000}'..='\u{323af}')
}

/// A character that draws nothing or changes the order of others.
fn hidden(ch: char, previous: Option<char>, next: Option<char>) -> bool {
    match ch {
        // A joiner inside an emoji sequence and an emoji's own style.
        '\u{200d}' => !(previous.is_some_and(pictograph) && next.is_some_and(pictograph)),
        // One of them, and behind a sign that it changes: a run of them
        // could carry a text nobody sees.
        '\u{fe0e}' | '\u{fe0f}' => !previous.is_some_and(|p| {
            let keycap = keycap(p) && next == Some('\u{20e3}');
            p != '\u{fe0f}' && pictograph(p) || keycap
        }),
        _ => matches!(ch,
            '\0'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}' | '\u{1160}'
            | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0d}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}'
        ),
    }
}

fn pictograph(ch: char) -> bool {
    matches!(ch,
        '\u{a9}' | '\u{ae}' | '\u{fe0f}'
        | '\u{203c}'..='\u{2bff}'
        | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
        | '\u{1f000}'..='\u{1faff}')
}

fn keycap(ch: char) -> bool {
    ch.is_ascii_digit() || matches!(ch, '#' | '*')
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
