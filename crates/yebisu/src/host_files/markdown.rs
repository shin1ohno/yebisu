//! A small Markdown reader for host files. The text is untrusted: every pass
//! is a single loop over it (no recursion, no search from each character to
//! the end), and what is kept is bounded. It reads what agents write:
//! headings, paragraphs, lists, tasks, quotes, tables, fenced and indented
//! code, rules, emphasis, code spans and links. HTML stays as its text.
use super::{
    language::Language,
    lexer::{Colours, Lexer},
    text,
};

mod inline;
pub(crate) use inline::Inline;

/// Blocks kept; `Document::cut` says there are more.
const MAX_BLOCKS: usize = 4000;
/// Characters of one source line, and of one paragraph.
const MAX_LINE: usize = 16_000;
/// Characters of one line of code.
const MAX_CODE_LINE: usize = 2000;
const MAX_COLUMNS: usize = 24;
/// Rows of one table and lines of one code block; the rest is in Source.
const MAX_ROWS: usize = 300;
/// Deepest list or quote drawn; deeper ones are drawn at this depth.
const MAX_DEPTH: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Document {
    pub(crate) blocks: Vec<Block>,
    /// The document goes on past `MAX_BLOCKS`.
    pub(crate) cut: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    /// How many quotes it is in.
    pub(crate) quote: usize,
    pub(crate) kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Heading {
        level: usize,
        text: Inline,
    },
    Paragraph(Inline),
    Item {
        depth: usize,
        /// `•`, `1.`, `☐` or `☑`.
        marker: String,
        text: Inline,
    },
    Code {
        language: String,
        lines: Vec<String>,
        /// Each line's colours.
        colours: Vec<Colours>,
    },
    Table {
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
    },
    Rule,
}

/// The text being collected until a blank line or another block ends it.
enum Open {
    None,
    Text(String),
    Item {
        depth: usize,
        marker: String,
        text: String,
    },
    Fence {
        mark: char,
        length: usize,
        indent: usize,
        language: String,
        lines: Vec<String>,
    },
    Indented(Vec<String>),
    Table {
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
        /// The row of dashes was read.
        ruled: bool,
    },
}

struct Reader {
    document: Document,
    open: Open,
    quote: usize,
    /// Whether the last block was a list, whose items indented text follows.
    in_list: bool,
}

fn code(language: String, lines: Vec<String>) -> Kind {
    let mut lexer = Lexer::new(Language::for_tag(&language));
    Kind::Code {
        colours: lines.iter().map(|line| lexer.line(line)).collect(),
        language,
        lines,
    }
}

/// Keeps `MAX_ROWS` of `rows` and says how many were dropped.
fn shorten<T>(rows: &mut Vec<T>) -> usize {
    let left = rows.len().saturating_sub(MAX_ROWS);
    rows.truncate(MAX_ROWS);
    left
}

pub(crate) fn parse(source: &str) -> Document {
    let mut reader = Reader {
        document: Document::default(),
        open: Open::None,
        quote: 0,
        in_list: false,
    };
    let mut lines = source.lines().peekable();
    // Front matter: `---`, fields, `---`, only at the very top.
    if source.starts_with("---\n") && source[4..].lines().take(200).any(|line| line == "---") {
        lines.next();
        let fields = lines.by_ref().take_while(|line| *line != "---");
        let lines = fields.map(|line| text::line(line, MAX_CODE_LINE)).collect();
        reader.push(code("yaml".into(), lines));
    }
    while let Some(raw) = lines.next() {
        if reader.document.cut {
            break;
        }
        let next = lines.peek().copied().unwrap_or_default();
        reader.line(&text::line(raw, MAX_LINE), next);
    }
    reader.close();
    reader.document
}

impl Reader {
    fn push(&mut self, mut kind: Kind) {
        if self.document.blocks.len() >= MAX_BLOCKS {
            self.document.cut = true;
            return;
        }
        self.in_list = matches!(kind, Kind::Item { .. });
        let quote = self.quote;
        let left = match &mut kind {
            Kind::Code { lines, colours, .. } => {
                shorten(colours);
                shorten(lines)
            }
            Kind::Table { rows, .. } => shorten(rows),
            _ => 0,
        };
        self.document.blocks.push(Block { quote, kind });
        if left > 0 {
            let text = format!("… {left} more lines in Source");
            let kind = Kind::Paragraph(inline::parse(&text));
            self.document.blocks.push(Block { quote, kind });
        }
    }

    /// Ends the block being collected.
    fn close(&mut self) {
        match std::mem::replace(&mut self.open, Open::None) {
            Open::None => {}
            Open::Text(text) => self.push(Kind::Paragraph(inline::parse(&text))),
            Open::Item {
                depth,
                marker,
                text,
            } => self.push(Kind::Item {
                depth,
                marker,
                text: inline::parse(&text),
            }),
            Open::Fence {
                language, lines, ..
            } => self.push(code(language, lines)),
            Open::Indented(mut lines) => {
                while lines.last().is_some_and(|line| line.trim().is_empty()) {
                    lines.pop();
                }
                self.push(code(String::new(), lines));
            }
            Open::Table { head, rows, .. } => self.push(Kind::Table { head, rows }),
        }
    }

    fn line(&mut self, whole: &str, next: &str) {
        // Quote marks before anything else, so a fence in a quote is one.
        let (quote, line) = unquoted(whole);
        if let Open::Fence {
            mark,
            length,
            indent,
            lines,
            ..
        } = &mut self.open
        {
            let line = if self.quote > 0 { line } else { whole };
            let trimmed = line.trim();
            let closes = trimmed.chars().all(|ch| ch == *mark) && trimmed.len() >= *length;
            if closes || quote < self.quote {
                let ended = !closes;
                self.close();
                if ended {
                    self.line(whole, next);
                }
                return;
            }
            let start = line.len() - line.trim_start_matches(' ').len();
            lines.push(text::line(&line[start.min(*indent)..], MAX_CODE_LINE));
            return;
        }
        if quote != self.quote && !(quote < self.quote && self.collecting() && !line.is_empty()) {
            self.close();
            self.quote = quote;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let content = line.trim();
        if content.is_empty() {
            match &mut self.open {
                Open::Indented(lines) => lines.push(String::new()),
                _ => self.close(),
            }
            return;
        }
        if let Open::Indented(lines) = &mut self.open {
            if indent >= 4 {
                lines.push(text::line(&line[4..], MAX_CODE_LINE));
                return;
            }
            self.close();
        }
        if let Open::Table { head, rows, ruled } = &mut self.open {
            if !*ruled {
                *ruled = true;
                return;
            }
            if content.contains('|') {
                let columns = head.len();
                let mut row = cells(content);
                row.resize(columns, Inline::default());
                rows.push(row);
                return;
            }
            self.close();
        }
        if indent >= 4 && !self.in_list && matches!(self.open, Open::None) {
            self.open = Open::Indented(vec![text::line(&line[4..], MAX_CODE_LINE)]);
            return;
        }
        if let Some((mark, length, info)) = fence(content) {
            self.close();
            let language = info.split_whitespace().next().unwrap_or_default();
            self.open = Open::Fence {
                mark,
                length,
                indent,
                language: text::line(language, 40),
                lines: Vec::new(),
            };
            return;
        }
        // `===` or `---` under text makes that text a heading.
        if let Open::Text(text) = &self.open
            && (content.chars().all(|ch| ch == '=') || content.chars().all(|ch| ch == '-'))
        {
            let level = if content.starts_with('=') { 1 } else { 2 };
            let text = inline::parse(text);
            self.open = Open::None;
            self.push(Kind::Heading { level, text });
            return;
        }
        if rule(content) {
            self.close();
            self.push(Kind::Rule);
            return;
        }
        if let Some((level, title)) = heading(content) {
            self.close();
            let text = inline::parse(title);
            self.push(Kind::Heading { level, text });
            return;
        }
        if let Some((marker, rest)) = item(content) {
            self.close();
            self.open = Open::Item {
                depth: (indent / 2).min(MAX_DEPTH),
                marker,
                text: rest.to_owned(),
            };
            return;
        }
        if !self.collecting() && content.contains('|') && divider(unquoted(next).1.trim()) {
            let head = cells(content);
            if head.len() == columns(unquoted(next).1.trim()) {
                self.open = Open::Table {
                    head,
                    rows: Vec::new(),
                    ruled: false,
                };
                return;
            }
        }
        match &mut self.open {
            Open::Text(text) | Open::Item { text, .. } => {
                if text.len() < MAX_LINE {
                    text.push(if line.ends_with("  ") { '\n' } else { ' ' });
                    text.push_str(content);
                }
            }
            _ => self.open = Open::Text(content.to_owned()),
        }
    }

    fn collecting(&self) -> bool {
        matches!(self.open, Open::Text(_) | Open::Item { .. })
    }
}

/// How many `>` a line starts with, and the rest.
fn unquoted(mut line: &str) -> (usize, &str) {
    let mut depth = 0;
    while let Some(rest) = line
        .trim_start_matches(' ')
        .strip_prefix('>')
        .filter(|_| line.len() - line.trim_start_matches(' ').len() < 4)
    {
        depth += 1;
        line = rest.strip_prefix(' ').unwrap_or(rest);
    }
    (depth.min(MAX_DEPTH), line)
}

/// The fence `line` opens: its character, length and what follows.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let mark = line.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let length = line.len() - info.len();
    (length >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, length, info))
}

fn rule(line: &str) -> bool {
    let mark = line.chars().next().unwrap_or_default();
    matches!(mark, '-' | '*' | '_')
        && line.chars().all(|ch| ch == mark || ch == ' ')
        && line.chars().filter(|ch| *ch == mark).count() >= 3
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let rest = line.trim_start_matches('#');
    let level = line.len() - rest.len();
    let spaced = rest.is_empty() || rest.starts_with(' ');
    ((1..=6).contains(&level) && spaced)
        .then(|| (level, rest.trim().trim_end_matches('#').trim_end()))
}

/// A list item's marker as drawn, and its text.
fn item(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix(['-', '*', '+']) {
        let rest = rest.strip_prefix(' ')?.trim_start();
        for (box_, marker) in [("[ ]", "☐"), ("[x]", "☑"), ("[X]", "☑")] {
            if let Some(task) = rest.strip_prefix(box_).and_then(|r| r.strip_prefix(' ')) {
                return Some((marker.into(), task));
            }
        }
        return Some(("•".into(), rest));
    }
    let digits = line.len()
        - line
            .trim_start_matches(|ch: char| ch.is_ascii_digit())
            .len();
    let rest = line[digits..].strip_prefix(['.', ')'])?.strip_prefix(' ')?;
    (1..=9)
        .contains(&digits)
        .then(|| (format!("{}.", &line[..digits]), rest.trim_start()))
}

/// Whether `line` is the row of dashes under a table's head.
fn divider(line: &str) -> bool {
    line.contains('-')
        && line.contains('|')
        && line.chars().all(|ch| matches!(ch, '-' | ':' | '|' | ' '))
}

/// A row's text without the bars at its ends.
fn row(line: &str) -> &str {
    let line = line.strip_prefix('|').unwrap_or(line);
    match line.strip_suffix('|') {
        Some(cut) if !cut.ends_with('\\') => cut,
        _ => line,
    }
}

fn columns(line: &str) -> usize {
    row(line).split('|').count().min(MAX_COLUMNS)
}

fn cells(line: &str) -> Vec<Inline> {
    let mut cells = vec![String::new()];
    let mut chars = row(line).chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.next_if_eq(&'|').is_some() => {
                if let Some(cell) = cells.last_mut() {
                    cell.push('|');
                }
            }
            '|' if cells.len() == MAX_COLUMNS => break,
            '|' => cells.push(String::new()),
            ch => {
                if let Some(cell) = cells.last_mut() {
                    cell.push(ch);
                }
            }
        }
    }
    cells
        .iter()
        .map(|cell| inline::parse(cell.trim()))
        .collect()
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
