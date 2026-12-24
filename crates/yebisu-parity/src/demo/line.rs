//! Text with tones: every line the demo shows. Text is cleaned before it
//! enters a line, so a line holds no control character and no bidi switch.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

/// How a span is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The terminal's own text.
    Plain,
    /// Less important.
    Dim,
    /// Bold.
    Strong,
    /// The agent's colour, cyan.
    Accent,
    /// Green.
    Good,
    /// Yellow.
    Warn,
    /// Red.
    Bad,
}

impl Tone {
    /// The SGR number, or none for plain text.
    fn sgr(self) -> Option<u8> {
        match self {
            Self::Plain => None,
            Self::Strong => Some(1),
            Self::Dim => Some(2),
            Self::Bad => Some(31),
            Self::Good => Some(32),
            Self::Warn => Some(33),
            Self::Accent => Some(36),
        }
    }
}

/// A piece of a line in one tone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// How to draw it.
    pub tone: Tone,
    /// What it says: no control characters.
    pub text: String,
}

/// One line of a terminal, before it wraps.
pub type Line = Vec<Span>;

/// The longest transcript line, in bytes.
const MAX_LINE: usize = 2_048;

/// One span.
pub(super) fn span(tone: Tone, text: impl Into<String>) -> Span {
    let mut text = text.into();
    if text.len() > MAX_LINE {
        text.truncate(text.floor_char_boundary(MAX_LINE));
        text.push('…');
    }
    Span { tone, text }
}

/// A line of one span.
pub(super) fn line(tone: Tone, text: impl Into<String>) -> Line {
    vec![span(tone, text)]
}

/// Characters that move, hide or reorder other text.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}')
}

/// `text` as plain text of at most `limit` bytes, and whether it was cut.
/// Newlines stay, a tab becomes spaces, and hidden characters go.
pub(super) fn clean(text: &str, limit: usize) -> (String, bool) {
    let mut out = String::with_capacity(text.len().min(limit));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let piece = match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                '\n'
            }
            '\u{2028}' | '\u{2029}' => '\n',
            '\t' => {
                if out.len() + 4 > limit {
                    return (out, true);
                }
                out.push_str("    ");
                continue;
            }
            '\n' => '\n',
            c if hidden(c) => continue,
            c => c,
        };
        if out.len() + piece.len_utf8() > limit {
            return (out, true);
        }
        out.push(piece);
    }
    (out, false)
}

/// The first line of cleaned `text` that says something, in `limit` characters.
pub(super) fn headline(text: &str, limit: usize) -> String {
    let first = text.lines().map(str::trim).find(|line| !line.is_empty());
    let mut graphemes = first.unwrap_or_default().graphemes(true);
    let mut out: String = graphemes.by_ref().take(limit).collect();
    if graphemes.next().is_some() {
        out.push('…');
    }
    span(Tone::Plain, out).text
}

/// The most cells any terminal gives `text`: joined emoji count in full,
/// because a terminal without grapheme clusters draws each part.
pub(super) fn cells(text: &str) -> usize {
    let wide = |c: char| c.width().unwrap_or(0) + usize::from(c == '\u{fe0f}');
    text.chars().map(wide).sum()
}

/// `line` within `cols` cells, with an ellipsis when something is left out.
pub(super) fn clip(line: &Line, cols: usize) -> Line {
    if line.iter().map(|span| cells(&span.text)).sum::<usize>() <= cols {
        return line.clone();
    }
    let room = cols.saturating_sub(1);
    let mut used = 0;
    let mut out = Line::new();
    for part in line {
        let mut text = String::new();
        for grapheme in part.text.graphemes(true) {
            let width = cells(grapheme);
            if used + width > room {
                if cols > 0 {
                    text.push('…');
                }
                out.push(span(part.tone, text));
                return out;
            }
            used += width;
            text.push_str(grapheme);
        }
        out.push(span(part.tone, text));
    }
    out
}

/// Appends `line` as terminal bytes.
pub(super) fn write(line: &Line, out: &mut Vec<u8>) {
    for span in line.iter().filter(|span| !span.text.is_empty()) {
        match span.tone.sgr() {
            Some(number) => {
                out.extend(format!("\x1b[{number}m").bytes());
                out.extend(span.text.bytes());
                out.extend(b"\x1b[0m");
            }
            None => out.extend(span.text.bytes()),
        }
    }
}

/// Whether `text` has kana or kanji, so an answer can be in Japanese.
pub(super) fn japanese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'))
}
