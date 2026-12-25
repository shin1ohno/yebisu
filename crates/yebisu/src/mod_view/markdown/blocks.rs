//! Markdown's blocks, line by line. Lists and quotes are a depth, not a
//! tree, so no input nests this reader.
use super::{Align, Body, Place, Writer, inline};

/// The deepest list or quote drawn; what is deeper stands at this depth.
pub(super) const DEPTH: u8 = 8;
/// The widest table; a wider one is text.
const COLUMNS: usize = 32;
/// Columns a tab stands for at the start of a line.
const TAB: usize = 4;
/// The longest language name kept.
const LANGUAGE: usize = 32;

pub(super) fn read(source: &str, writer: &mut Writer<'_>) {
    let mut reader = Reader {
        writer,
        items: Vec::new(),
        place: Place::default(),
        open: None,
    };
    let mut rest = source;
    while !rest.is_empty() {
        // One line fills at most a table row, and what is open needs room too.
        if !reader.writer.fits(COLUMNS + 4) {
            reader.close();
            reader.writer.rest(rest);
            return;
        }
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        reader.line(line.strip_suffix('\r').unwrap_or(line));
        rest = after;
    }
    reader.close();
}

enum Open {
    Paragraph {
        place: Place,
        text: String,
    },
    Fence {
        place: Place,
        sign: char,
        count: usize,
        /// The columns before the fence, taken off each line.
        indent: usize,
        language: String,
        text: String,
    },
    /// A code block by indentation.
    Indented {
        place: Place,
        indent: usize,
        text: String,
    },
    Table {
        place: Place,
        align: Vec<Align>,
        first: usize,
        rows: usize,
    },
}

struct Reader<'a, 'b> {
    writer: &'a mut Writer<'b>,
    /// The column the content of each open list item starts at.
    items: Vec<usize>,
    /// Where the next block stands; its marker is taken by the block.
    place: Place,
    open: Option<Open>,
}

impl Reader<'_, '_> {
    fn line(&mut self, line: &str) {
        let (quote, inside) = unquoted(line);
        if self.fenced(quote, inside, line) {
            return;
        }
        let (indent, words) = indented(inside);
        let words = words.trim_end_matches('\t');
        if words.trim().is_empty() {
            if let Some(Open::Indented { text, .. }) = &mut self.open {
                text.push('\n');
            } else {
                self.close();
            }
            return;
        }
        let lazy = matches!(self.open, Some(Open::Paragraph { .. }));
        if quote != self.place.quote && !(lazy && quote < self.place.quote && is_text(words)) {
            self.close();
            self.items.clear();
            self.place.quote = quote;
            self.place.marker = None;
        }
        let in_items = self.items.iter().take_while(|at| **at <= indent).count();
        // Text right under an item's text goes on with it.
        if in_items < self.items.len() && !(lazy && is_text(words)) {
            self.close();
            self.items.truncate(in_items);
            self.place.marker = None;
        }
        self.content(indent, words);
    }

    /// Reads the line as content of the open fence. Whether it was one.
    fn fenced(&mut self, quote: u8, inside: &str, line: &str) -> bool {
        let Some(Open::Fence {
            place,
            sign,
            count,
            indent,
            text,
            ..
        }) = &mut self.open
        else {
            return false;
        };
        if quote < place.quote {
            self.close();
            return false;
        }
        let line = if place.quote == 0 { line } else { inside };
        let words = line.trim();
        let run = words.len() - words.trim_start_matches(*sign).len();
        if run >= *count && run == words.len() {
            self.close();
            return true;
        }
        text.push_str(without_indent(line, *indent));
        text.push('\n');
        true
    }

    fn content(&mut self, mut indent: usize, mut words: &str) {
        // `- - a`: one line can open several items.
        loop {
            let base = self.items.last().copied().unwrap_or(0);
            let deep = indent >= base + TAB;
            if deep && !matches!(self.open, Some(Open::Paragraph { .. } | Open::Table { .. })) {
                self.indented(base + TAB, indent, words);
                return;
            }
            if deep {
                break;
            }
            if self.setext(words) {
                return;
            }
            if is_rule(words) {
                self.close();
                self.place.marker = None;
                self.writer.block(self.place.clone(), Body::Rule);
                return;
            }
            let Some(item) = Item::of(words) else {
                break;
            };
            let running = matches!(self.open, Some(Open::Paragraph { .. }));
            if running && !item.interrupts() {
                break;
            }
            self.close();
            if self.items.len() < usize::from(DEPTH) {
                self.items.push(indent + item.width);
            }
            self.place.marker = Some(item.marker);
            indent += item.width;
            words = item.rest;
            if words.is_empty() {
                return;
            }
        }
        self.block(indent, words);
    }

    fn block(&mut self, indent: usize, words: &str) {
        if let Some((level, title)) = heading(words) {
            self.close();
            let place = self.take_place();
            let piece = inline::read(title, self.writer.options, self.writer.budget);
            let piece = self.writer.piece(piece);
            self.writer.block(place, Body::Heading { level, piece });
        } else if let Some((sign, count, language)) = fence(words) {
            self.close();
            self.open = Some(Open::Fence {
                place: self.take_place(),
                sign,
                count,
                indent,
                language,
                text: String::new(),
            });
        } else if let Some(Open::Table { align, rows, .. }) = &mut self.open {
            let columns = align.len();
            *rows += 1;
            self.row(words, columns);
        } else if !self.table(words) {
            self.paragraph(words);
        }
    }

    fn paragraph(&mut self, words: &str) {
        if let Some(Open::Paragraph { text, .. }) = &mut self.open {
            text.push('\n');
            text.push_str(words);
        } else {
            self.close();
            self.open = Some(Open::Paragraph {
                place: self.take_place(),
                text: words.to_owned(),
            });
        }
    }

    fn indented(&mut self, base: usize, indent: usize, words: &str) {
        let line = |text: &mut String| {
            text.extend(std::iter::repeat_n(' ', indent.saturating_sub(base)));
            text.push_str(words);
            text.push('\n');
        };
        if let Some(Open::Indented { text, indent, .. }) = &mut self.open
            && *indent == base
        {
            line(text);
            return;
        }
        self.close();
        let mut text = String::new();
        line(&mut text);
        self.open = Some(Open::Indented {
            place: self.take_place(),
            indent: base,
            text,
        });
    }

    /// `===` or `---` under a paragraph makes it a heading.
    fn setext(&mut self, words: &str) -> bool {
        let words = words.trim_end();
        let level = match words.chars().next() {
            Some('=') => 1,
            Some('-') => 2,
            _ => return false,
        };
        let sign = if level == 1 { '=' } else { '-' };
        if !words.trim_start_matches(sign).is_empty() {
            return false;
        }
        let Some(Open::Paragraph { place, text }) = &self.open else {
            return false;
        };
        let (place, text) = (place.clone(), text.clone());
        self.open = None;
        let piece = inline::read(text.trim(), self.writer.options, self.writer.budget);
        let piece = self.writer.piece(piece);
        self.writer.block(place, Body::Heading { level, piece });
        true
    }

    /// The line under a paragraph's last line that makes it a table's head.
    fn table(&mut self, words: &str) -> bool {
        let Some(align) = delimiters(words) else {
            return false;
        };
        let Some(Open::Paragraph { place, text }) = &mut self.open else {
            return false;
        };
        let at = text.rfind('\n').map_or(0, |at| at + 1);
        let head = text.get(at..).unwrap_or_default().to_owned();
        if cells(&head).len() != align.len() || align.len() > COLUMNS {
            return false;
        }
        text.truncate(at);
        let mut place = place.clone();
        if at > 0 {
            place.marker = None;
            self.close();
        }
        let first = self.writer.document.pieces.len();
        let columns = align.len();
        self.open = Some(Open::Table {
            place,
            align,
            first,
            rows: 1,
        });
        self.row(&head, columns);
        true
    }

    fn row(&mut self, words: &str, columns: usize) {
        let cells = cells(words);
        for column in 0..columns {
            let source = cells.get(column).map(String::as_str).unwrap_or_default();
            let mut piece = inline::read(source, self.writer.options, self.writer.budget);
            piece.cell = true;
            piece.row_goes_on = column + 1 < columns;
            self.writer.piece(piece);
        }
    }

    fn take_place(&mut self) -> Place {
        let place = Place {
            indent: self.items.len().min(usize::from(DEPTH)) as u8,
            ..self.place.clone()
        };
        self.place.marker = None;
        place
    }

    fn close(&mut self) {
        match self.open.take() {
            None => {}
            Some(Open::Paragraph { place, text }) => {
                let text = text.trim();
                if !text.is_empty() {
                    self.writer.text(place, text);
                }
            }
            Some(Open::Fence {
                place,
                language,
                text,
                ..
            }) => {
                let text = text.strip_suffix('\n').unwrap_or(&text);
                self.writer.code(place, &language, text);
            }
            Some(Open::Indented { place, text, .. }) => {
                self.writer.code(place, "", text.trim_end_matches('\n'));
            }
            Some(Open::Table {
                place,
                align,
                first,
                rows,
            }) => {
                let body = Body::Table {
                    first,
                    columns: align.len(),
                    rows,
                    align,
                };
                self.writer.block(place, body);
            }
        }
    }
}

/// How many quotes the line is in, and the line without their signs.
fn unquoted(line: &str) -> (u8, &str) {
    let (mut depth, mut rest) = (0, line);
    while let Some(inside) = strip_quote(rest) {
        depth = (depth + 1).min(DEPTH);
        rest = inside;
    }
    (depth, rest)
}

fn strip_quote(line: &str) -> Option<&str> {
    let words = line.trim_start_matches(' ');
    let inside = words
        .strip_prefix('>')
        .filter(|_| line.len() - words.len() < TAB)?;
    Some(inside.strip_prefix(' ').unwrap_or(inside))
}

/// The columns before the words of the line, and the words.
fn indented(line: &str) -> (usize, &str) {
    let words = line.trim_start_matches([' ', '\t']);
    let blank = line.get(..line.len() - words.len()).unwrap_or_default();
    let columns = blank.chars().fold(0, |columns, c| match c {
        '\t' => (columns / TAB + 1) * TAB,
        _ => columns + 1,
    });
    (columns, words)
}

fn without_indent(line: &str, indent: usize) -> &str {
    let blank = line.bytes().take(indent).take_while(|b| *b == b' ');
    line.get(blank.count()..).unwrap_or_default()
}

/// Whether the line is only text: nothing that starts a block.
fn is_text(words: &str) -> bool {
    !is_rule(words)
        && Item::of(words).is_none()
        && heading(words).is_none()
        && fence(words).is_none()
}

fn is_rule(words: &str) -> bool {
    let mut signs = words.chars().filter(|c| !c.is_whitespace());
    let Some(sign @ ('-' | '*' | '_')) = signs.next() else {
        return false;
    };
    signs.clone().count() >= 2 && signs.all(|c| c == sign)
}

fn heading(words: &str) -> Option<(u8, &str)> {
    let title = words.trim_start_matches('#');
    let level = words.len() - title.len();
    let blank = title.is_empty() || title.starts_with([' ', '\t']);
    if !(1..=6).contains(&level) || !blank {
        return None;
    }
    let title = title.trim();
    let bare = title.trim_end_matches('#');
    let closed = bare.is_empty() || bare.ends_with([' ', '\t']);
    let title = if closed { bare.trim_end() } else { title };
    Some((level as u8, title))
}

fn fence(words: &str) -> Option<(char, usize, String)> {
    let sign = words.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = words.trim_start_matches(sign);
    let count = words.len() - info.len();
    if count < 3 || (sign == '`' && info.contains('`')) {
        return None;
    }
    let language = info.split_whitespace().next().unwrap_or_default();
    Some((sign, count, language.chars().take(LANGUAGE).collect()))
}

struct Item<'a> {
    marker: String,
    /// The columns up to its content.
    width: usize,
    rest: &'a str,
    number: Option<u32>,
}

impl<'a> Item<'a> {
    fn of(words: &'a str) -> Option<Self> {
        let digits = words.bytes().take_while(u8::is_ascii_digit).count();
        let (sign, number) = match digits {
            0 => (words.chars().next().filter(|c| "-*+".contains(*c))?, None),
            1..=9 => {
                let number = words.get(..digits)?.parse().ok()?;
                let sign = words.get(digits..)?.chars().next();
                (sign.filter(|c| ".)".contains(*c))?, Some(number))
            }
            _ => return None,
        };
        let after = words.get(digits + 1..)?;
        if !after.is_empty() && !after.starts_with([' ', '\t']) {
            return None;
        }
        let (gap, rest) = indented(after);
        // Five blanks and more belong to code inside the item.
        let gap = if rest.is_empty() || gap > TAB { 1 } else { gap };
        let marker = number.map_or("•".into(), |number| format!("{number}{sign}"));
        let task = number.is_none().then(|| task(rest)).flatten();
        let (marker, rest) = task.unwrap_or((marker, rest));
        Some(Self {
            marker,
            width: digits + 1 + gap,
            rest,
            number,
        })
    }

    /// Whether it ends a paragraph above it: `1986. A year.` does not.
    fn interrupts(&self) -> bool {
        !self.rest.is_empty() && self.number.is_none_or(|number| number == 1)
    }
}

fn task(words: &str) -> Option<(String, &str)> {
    let done = |sign: &str, shown: &str| {
        let rest = words.strip_prefix(sign)?;
        rest.starts_with(' ')
            .then(|| (shown.to_owned(), rest.trim_start()))
    };
    done("[ ]", "☐")
        .or_else(|| done("[x]", "☑"))
        .or_else(|| done("[X]", "☑"))
}

/// The alignments in a table's second line.
fn delimiters(words: &str) -> Option<Vec<Align>> {
    let ours = |b: u8| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t');
    if !words.contains('|') && !words.contains(':') || !words.bytes().all(ours) {
        return None;
    }
    let cells = cells(words);
    cells
        .iter()
        .map(|cell| {
            let start = cell.strip_prefix(':');
            let dashes = start.unwrap_or(cell);
            let end = dashes.strip_suffix(':');
            let dashes = end.unwrap_or(dashes);
            let all = !dashes.is_empty() && dashes.bytes().all(|b| b == b'-');
            all.then_some(match (start, end) {
                (Some(_), Some(_)) => Align::Center,
                (None, Some(_)) => Align::End,
                _ => Align::Start,
            })
        })
        .collect()
}

/// The cells of a table line; `\|` is no border.
fn cells(words: &str) -> Vec<String> {
    let words = words.trim();
    let words = words.strip_prefix('|').unwrap_or(words);
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for c in words.chars() {
        if c == '|' && !escaped {
            cells.push(String::new());
        } else if let Some(cell) = cells.last_mut() {
            if c == '|' {
                cell.pop();
            }
            cell.push(c);
        }
        escaped = c == '\\' && !escaped;
    }
    if cells.len() > 1 && cells.last().is_some_and(|cell| cell.trim().is_empty()) {
        cells.pop();
    }
    for cell in &mut cells {
        *cell = cell.trim().to_owned();
    }
    cells
}
