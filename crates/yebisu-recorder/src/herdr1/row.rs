//! Rows of a screen as text and colours. The server's answer is parsed into
//! these and written again from them, so no other escape sequence in it can
//! reach a recording.

use unicode_width::UnicodeWidthChar;

/// Bytes of the colours and attributes one stretch of text may carry.
const MAX_STYLE: usize = 256;
/// Bytes of one row: its cells with every combining mark a program adds.
const MAX_ROW: usize = 256 << 10;

/// A row that is not for the recording. It looks blank and counts as blank for
/// search, but no program writes just this.
pub const VEIL: &str = "\u{a0} \u{a0}";

/// Text in one style. `style` holds the SGR sequences since the last reset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub style: String,
    pub text: String,
}

/// One row of a screen, without the blanks at its end that nothing coloured.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub spans: Vec<Span>,
    /// The program's line goes on in the next row: the terminal broke it.
    pub wrapped: bool,
}

impl Row {
    pub fn plain(text: &str, wrapped: bool) -> Self {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        let spans = if text.is_empty() {
            Vec::new()
        } else {
            vec![Span {
                style: String::new(),
                text,
            }]
        };
        Self { spans, wrapped }
    }

    pub fn text(&self) -> String {
        self.spans.iter().map(|span| span.text.as_str()).collect()
    }

    pub fn chars(&self) -> impl Iterator<Item = char> + '_ {
        self.spans.iter().flat_map(|span| span.text.chars())
    }

    pub fn is_veil(&self) -> bool {
        self.text().trim_end_matches(' ') == VEIL
    }

    pub fn is_blank(&self) -> bool {
        self.chars().all(|c| c == ' ')
    }

    /// Whether `now` is this row, with more behind it or not.
    pub fn goes_on_in(&self, now: &Self) -> bool {
        self.is_veil() == now.is_veil() && now.text().starts_with(self.text().trim_end())
    }

    /// Cells the text takes in the emulator that replays it.
    pub fn width(&self) -> usize {
        self.chars().map(cells).sum()
    }

    /// The same words in the same cells, whatever their colours.
    pub fn same_text(&self, other: &Self) -> bool {
        self.text().trim_end() == other.text().trim_end() && self.is_veil() == other.is_veil()
    }
}

/// Cells one character takes, as the replaying emulator counts them.
pub fn cells(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// Characters that are not blank: what a wrapped line and its rows share
/// whatever happened to the blanks at the break.
pub fn ink(text: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    text.filter(|c| !c.is_whitespace())
}

/// Breaks a line where a terminal `cols` wide does. The rows joined are the
/// line again; an empty line is one empty row.
pub fn fold(line: &str, cols: u16) -> Vec<&str> {
    let cols = usize::from(cols.max(2));
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (at, c) in line.char_indices() {
        let width = cells(c);
        if used + width > cols {
            rows.push(&line[start..at]);
            (start, used) = (at, 0);
        }
        used += width;
    }
    rows.push(&line[start..]);
    rows
}

/// Parses an ANSI answer of `pane.read`: rows separated by line breaks, each
/// text with SGR sequences. Anything else in it is dropped.
pub fn parse(answer: &str, max_rows: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut style = String::new();
    for line in answer.split('\n').take(max_rows) {
        let end = line.floor_char_boundary(MAX_ROW);
        rows.push(row(&line[..end], &mut style));
    }
    // An empty answer is an empty screen, not one empty row.
    while rows.last().is_some_and(|row| row.spans.is_empty()) {
        rows.pop();
    }
    rows
}

fn row(line: &str, style: &mut String) -> Row {
    let mut row = Row::default();
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            let (sequence, after) = escape(rest);
            if let Some(parameters) = sequence {
                restyle(parameters, style);
            }
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if c.is_control() {
            continue;
        }
        match row.spans.last_mut() {
            Some(span) if span.style == *style => span.text.push(c),
            _ => row.spans.push(Span {
                style: style.clone(),
                text: c.to_string(),
            }),
        }
    }
    row
}

/// Splits an escape sequence off the front of `text`; its parameters when it
/// sets colours or attributes.
fn escape(text: &str) -> (Option<&str>, &str) {
    let after = &text[1..];
    let Some(body) = after.strip_prefix('[') else {
        // Not a control sequence: only the escape character goes. What follows
        // is shown, which is the safe way to be wrong.
        return (None, after);
    };
    let Some(end) = body.find(|c: char| ('@'..='~').contains(&c)) else {
        return (None, "");
    };
    let (parameters, rest) = body.split_at(end);
    let colours = rest.starts_with('m')
        && parameters
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b';' | b':'));
    (colours.then_some(parameters), &rest[1..])
}

fn restyle(parameters: &str, style: &mut String) {
    if parameters.is_empty() || parameters == "0" {
        style.clear();
        return;
    }
    if style.len() + parameters.len() + 3 <= MAX_STYLE {
        style.push_str("\x1b[");
        style.push_str(parameters);
        style.push('m');
    }
}

#[cfg(test)]
#[path = "row_tests.rs"]
mod tests;
