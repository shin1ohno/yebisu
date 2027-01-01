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
/// Letters and cells of one table or code block: it is laid out whole on the
/// UI thread whenever a part of it shows.
const MAX_LETTERS: usize = 30_000;
const MAX_CELLS: usize = 600;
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

/// The first rows or lines of a block, as many as one may draw.
struct Kept<T> {
    items: Vec<T>,
    letters: usize,
    /// How many came after those.
    left: usize,
}

impl<T> Kept<T> {
    const fn new() -> Self {
        Self {
            items: Vec::new(),
            letters: 0,
            left: 0,
        }
    }

    /// Whether another one of `letters` fits; it is counted either way.
    fn fits(&mut self, letters: usize, most: usize) -> bool {
        let fits = self.left == 0
            && self.items.len() < most.min(MAX_ROWS)
            && self.letters + letters <= MAX_LETTERS;
        if fits {
            self.letters += letters;
        } else {
            self.left += 1;
        }
        fits
    }
}

impl Kept<String> {
    fn line(&mut self, line: &str) {
        // `text::line` makes no line longer than this.
        if self.fits(line.len().min(MAX_CODE_LINE * 4), MAX_ROWS) {
            self.items.push(text::line(line, MAX_CODE_LINE));
        }
    }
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
        lines: Kept<String>,
    },
    Indented(Kept<String>),
    Table {
        head: Vec<Inline>,
        rows: Kept<Vec<Inline>>,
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
        let mut fields = Kept::new();
        for line in lines.by_ref().take_while(|line| *line != "---") {
            fields.line(line);
        }
        reader.push_cut(code("yaml".into(), fields.items), fields.left);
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
    fn push(&mut self, kind: Kind) {
        self.push_cut(kind, 0);
    }

    /// Adds `kind`, which `left` more lines were left out of.
    fn push_cut(&mut self, kind: Kind, left: usize) {
        if self.document.blocks.len() >= MAX_BLOCKS {
            self.document.cut = true;
            return;
        }
        self.in_list = matches!(kind, Kind::Item { .. });
        let quote = self.quote;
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
            } => self.push_cut(code(language, lines.items), lines.left),
            Open::Indented(mut lines) => {
                let end = |line: &String| line.trim().is_empty();
                while lines.left == 0 && lines.items.last().is_some_and(end) {
                    lines.items.pop();
                }
                self.push_cut(code(String::new(), lines.items), lines.left);
            }
            Open::Table { head, rows, .. } => {
                let (rows, left) = (rows.items, rows.left);
                self.push_cut(Kind::Table { head, rows }, left);
            }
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
            lines.line(&line[start.min(*indent)..]);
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
                Open::Indented(lines) => lines.line(""),
                _ => self.close(),
            }
            return;
        }
        if let Open::Indented(lines) = &mut self.open {
            if indent >= 4 {
                lines.line(&line[4..]);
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
                let columns = head.len().max(1);
                if rows.fits(content.len(), MAX_CELLS / columns) {
                    let mut row = cells(content);
                    row.resize(columns, Inline::default());
                    rows.items.push(row);
                }
                return;
            }
            self.close();
        }
        if indent >= 4 && !self.in_list && matches!(self.open, Open::None) {
            let mut lines = Kept::new();
            lines.line(&line[4..]);
            self.open = Open::Indented(lines);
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
                lines: Kept::new(),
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
                    rows: Kept::new(),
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
