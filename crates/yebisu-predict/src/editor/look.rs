//! What the text around the caret says about a key.

use super::{
    habits::Above,
    text::{After, Page, Place, Text},
};

/// Whether a line passed on the way `down` may have more rows than it is
/// taken to have.
pub(crate) fn doubtful(page: &Page, down: isize) -> bool {
    let to = page.caret.line.saturating_add_signed(down);
    let passed = if down < 0 {
        to.saturating_sub(1)..page.caret.line
    } else {
        page.caret.line..to.min(page.lines.len())
    };
    page.lines
        .get(passed)
        .is_some_and(|lines| lines.iter().any(|line| line.doubt))
}

/// Moves `down` lines, as near to `column` as the line allows. False when
/// that line is not known.
pub(crate) fn vertical(page: &mut Page, down: isize, column: usize) -> bool {
    let Some(line) = page.caret.line.checked_add_signed(down) else {
        return page.top;
    };
    if line >= page.lines.len() {
        return page.after == After::End;
    }
    page.caret.line = line;
    page.follow = true;
    let Some(text) = page.line().filter(|line| line.known) else {
        return false;
    };
    page.caret.at = if column == usize::MAX {
        text.len()
    } else {
        text.at_column(column)
    };
    true
}

/// The indent of the line where the block that `close` ends was opened.
pub(crate) fn block_indent(page: &Page, close: char) -> Option<usize> {
    let open = match close {
        ')' => '(',
        ']' => '[',
        _ => '{',
    };
    let mut depth = 0;
    for line in page.lines.get(..page.caret.line)?.iter().rev() {
        if !line.known || line.cut {
            return None;
        }
        for at in (0..line.len()).rev() {
            match line.first_char(at) {
                Some(c) if c == close => depth += 1,
                Some(c) if c == open && depth == 0 => return Some(line.indent()),
                Some(c) if c == open => depth -= 1,
                _ => {}
            }
        }
    }
    None
}

/// The opening bracket that the closing one right before the caret belongs to.
pub(crate) fn partner_place(page: &Page) -> Option<Place> {
    let before = page.caret.at.checked_sub(1)?;
    let close = page.line()?.first_char(before)?;
    let open = match close {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => return None,
    };
    let mut depth = 0;
    for (index, line) in page
        .lines
        .iter()
        .enumerate()
        .take(page.caret.line + 1)
        .rev()
    {
        let end = if index == page.caret.line {
            before
        } else {
            line.len()
        };
        for at in (0..end).rev() {
            match line.first_char(at) {
                Some(c) if c == close => depth += 1,
                Some(c) if c == open && depth == 0 => return Some(Place { line: index, at }),
                Some(c) if c == open => depth -= 1,
                _ => {}
            }
        }
    }
    None
}

/// The last of the first `at` glyphs that is not blank.
fn last_char(line: &Text, at: usize) -> Option<char> {
    let shown = line.glyphs.get(..at.min(line.len()))?;
    let last = shown.iter().rev().find(|glyph| !glyph.sym.blank())?;
    last.sym.as_str().chars().next()
}

/// Whether the first `at` glyphs end a statement, or there are none.
pub(crate) fn ends_statement(line: &Text, at: usize) -> bool {
    last_char(line, at).is_none_or(|c| matches!(c, ';' | '}' | '/'))
}

/// What the lines of a window say about the language they are in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Code {
    /// Lines end like those of a language with braces.
    pub(crate) braces: bool,
    /// Characters that end a line with a deeper one below, and by how many
    /// columns it is deeper.
    blocks: Vec<(char, i16)>,
}

impl Code {
    pub(crate) fn read(page: &Page) -> Self {
        let mut code = Self::default();
        let mut above: Option<(char, usize)> = None;
        for line in page.lines.iter().filter(|line| line.known) {
            let Some(last) = last_char(line, line.len()) else {
                continue;
            };
            code.braces |= matches!(last, '{' | ';');
            let indent = line.indent();
            if let Some((c, before)) = above
                && indent > before
                && let Ok(more) = i16::try_from(indent - before)
                && !code.blocks.iter().any(|(known, _)| *known == c)
            {
                code.blocks.push((c, more));
            }
            above = matches!(last, ':' | '{' | '(' | '[').then_some((last, indent));
        }
        code
    }

    /// Columns by which a block that `c` opens is deeper here.
    pub(crate) fn block(&self, c: char) -> Option<i16> {
        self.blocks
            .iter()
            .find(|(known, _)| *known == c)
            .map(|(_, more)| *more)
    }

    /// The same where only the indent holds a block together, as in Python.
    pub(crate) fn bare(&self) -> Option<i16> {
        self.block(':').filter(|_| !self.braces)
    }
}

/// What stands above a new line made behind the first `at` glyphs.
pub(crate) fn above(line: &Text, at: usize) -> Above {
    let shown = line.as_string(at);
    let text = shown.trim();
    let next = line.first_char(at);
    let last = text.chars().next_back();
    let pairs = [('(', ')'), ('[', ']'), ('{', '}')];
    if pairs
        .iter()
        .any(|&(a, b)| last == Some(a) && next == Some(b))
    {
        return Above::Between;
    }
    if line
        .glyphs
        .iter()
        .skip(at)
        .find(|glyph| !glyph.sym.blank())
        .is_some_and(|glyph| matches!(glyph.sym.as_str(), ")" | "]" | "}"))
    {
        return Above::Closes;
    }
    if let Some(c @ (':' | '{' | '(' | '[' | '\\' | '>')) = last {
        return Above::Ends(c);
    }
    let first = text.split_whitespace().next().unwrap_or("");
    if matches!(first, "return" | "break" | "continue" | "pass" | "raise") {
        return Above::Leaves;
    }
    match first.chars().next() {
        Some(c @ ('#' | '/' | '*' | '"' | '-' | '>' | '%' | ';')) => Above::Leader(c),
        _ => Above::Plain,
    }
}
