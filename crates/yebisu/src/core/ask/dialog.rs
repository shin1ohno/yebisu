//! The dialogs of the known programs, found in the rows of a screen as they
//! are drawn.
//!
//! A command can hold every mark that begins a question elsewhere: a rule, a
//! bullet, the program's own title. So a dialog is known by what no text
//! inside it can imitate: these programs keep the first columns for
//! themselves, and what they ask about stands behind a margin or a bar. All
//! that a dialog holds is kept as it is; only the margin and the bars go.

/// How a program sets its question apart from what stands above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// Under a solid line at the left edge; dashed lines there part what it
    /// is about from the rest: Claude Code.
    Ruled,
    /// In a frame, with another frame around what it is about: Gemini CLI.
    Boxed,
    /// Two columns from the left edge, under a title of its own: Codex.
    Titled,
}

/// A question in the layout of a known program.
#[derive(Debug, PartialEq)]
pub(super) struct Dialog {
    pub(super) layout: Layout,
    /// The row of the screen from which on all is its own.
    pub(super) top: usize,
    pub(super) lines: Lines,
    /// The program says that a part of it did not fit its terminal.
    pub(super) hidden: bool,
}

/// The words of a dialog and where they are set apart.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Lines {
    pub(super) words: Vec<String>,
    /// The lines that stand right under an empty row.
    pub(super) gaps: Vec<usize>,
    /// The lines right under an edge around what the question is about.
    pub(super) parts: Vec<usize>,
    /// No empty row stands above the first edge: the terminal is too low for
    /// all rows, and the program may have left some out.
    pub(super) closed: bool,
}

/// A row without the margin of its program.
enum Line {
    Words(String),
    Empty,
    Edge,
}

fn dashed(c: char) -> bool {
    matches!(c, '╌' | '╍' | '┄' | '┅' | '┈' | '┉')
}

fn solid(c: char) -> bool {
    matches!(c, '─' | '━' | '═' | '▔' | '▁')
}

fn bar(c: char) -> bool {
    matches!(c, '│' | '┃' | '║')
}

/// Whether a row consists of `drawn` alone, from the left edge on.
fn is_line(row: &str, drawn: impl Fn(char) -> bool) -> bool {
    row.starts_with(&drawn) && row.trim_end().chars().all(drawn)
}

fn blank(row: &str) -> bool {
    row.trim().is_empty()
}

/// A row behind the bar in front of it.
fn behind_bar(row: &str) -> Option<&str> {
    let row = row.strip_prefix(bar)?;
    Some(row.strip_prefix(' ').unwrap_or(row))
}

impl Lines {
    fn of(rows: Vec<Line>) -> Self {
        let mut lines = Self::default();
        let mut gap = false;
        for row in rows {
            match row {
                Line::Empty => gap = true,
                Line::Edge => {
                    lines.closed |= lines.parts.is_empty() && !gap;
                    lines.parts.push(lines.words.len());
                    gap = false;
                }
                Line::Words(words) if blank(&words) => gap = true,
                Line::Words(words) => {
                    if std::mem::take(&mut gap) {
                        lines.gaps.push(lines.words.len());
                    }
                    lines.words.push(close(words.trim()));
                }
            }
        }
        lines
    }
}

/// `words` without the long gaps that push the end of a line out of sight.
pub(super) fn close(words: &str) -> String {
    let mut closed = String::with_capacity(words.len());
    let mut gap = 0;
    for c in words.chars() {
        gap = if c.is_whitespace() { gap + 1 } else { 0 };
        if gap <= 2 {
            closed.push(c);
        }
    }
    closed
}

/// Under the last solid line at the left edge: whatever comes after it has a
/// margin, but for the dashed lines, and none is wider than that line.
fn ruled(rows: &[String]) -> Option<Dialog> {
    let at_edge = |row: &String| !blank(row) && !row.starts_with(' ') && !is_line(row, dashed);
    let rule = rows.iter().rposition(at_edge)?;
    let wide = |row: &str| super::parse::columns(row.trim_end());
    let below = &rows[rule + 1..];
    if !is_line(&rows[rule], solid) || below.iter().any(|row| wide(row) > wide(&rows[rule])) {
        return None;
    }
    let behind = |row: &String| match row.strip_prefix(' ') {
        _ if blank(row) => Line::Empty,
        Some(words) => Line::Words(words.to_owned()),
        None => Line::Edge,
    };
    let mut lines: Vec<Line> = below.iter().map(behind).collect();
    // What takes several rows has a bar in front of each of them; a single
    // row has none, so a bar there is its own.
    let mut from = 0;
    while from < lines.len() {
        let barred = |line: &Line| matches!(line, Line::Words(words) if words.starts_with(bar));
        let count = lines[from..].iter().take_while(|line| barred(line)).count();
        for line in lines[from..].iter_mut().take(count).filter(|_| count > 1) {
            if let Line::Words(words) = line {
                *words = behind_bar(words).unwrap_or_default().to_owned();
            }
        }
        from += count.max(1);
    }
    let lines = Lines::of(lines);
    (!lines.words.is_empty()).then_some(Dialog {
        layout: Layout::Ruled,
        top: rule + 1,
        lines,
        hidden: false,
    })
}

/// In the frame that is still open below the last row: each of its rows
/// begins with the frame's side, so that nothing inside can end it.
fn boxed(rows: &[String]) -> Option<Dialog> {
    let corner = |row: &str, corners: &str| {
        let mut row = row.chars();
        row.next().is_some_and(|c| corners.contains(c)) && row.next().is_some_and(solid)
    };
    let inside = |row: &String, left: usize| {
        let row = row.get(left..)?;
        let behind = behind_bar(row)?.trim_end();
        Some(behind.strip_suffix(bar).unwrap_or(behind).to_owned())
    };
    let (top, left) = (0..rows.len()).rev().find_map(|top| {
        let left = rows[top].len() - rows[top].trim_start().len();
        let framed = corner(&rows[top][left..], "╭┌┏╔")
            && top + 1 < rows.len()
            && rows[top + 1..]
                .iter()
                .all(|row| row.get(..left).is_some_and(blank) && row[left..].starts_with(bar));
        framed.then_some((top, left))
    })?;
    let mut open = false;
    let line = |row: &String| {
        let row = inside(row, left).unwrap_or_default();
        if open && corner(&row, "╰└┗╚") || !open && corner(&row, "╭┌┏╔") {
            open = !open;
            return Line::Edge;
        }
        match behind_bar(&row).filter(|_| open) {
            _ if blank(&row) => Line::Empty,
            Some(words) => {
                let words = words.trim_end();
                Line::Words(words.strip_suffix(bar).unwrap_or(words).to_owned())
            }
            None => Line::Words(row),
        }
    };
    let lines = Lines::of(rows[top + 1..].iter().map(line).collect());
    // `... 22 hidden (Ctrl+O) ...`
    let hides = |line: &String| line.contains("hidden (") && line.contains("...");
    (!lines.words.is_empty()).then_some(Dialog {
        layout: Layout::Boxed,
        top: top + 1,
        hidden: lines.words.iter().any(hides),
        lines,
    })
}

/// The first line of a question of Codex.
pub(super) fn is_title(line: &str) -> bool {
    const TITLES: [&str; 4] = [
        "Would you like to grant these permissions?",
        "Would you like to make the following edits?",
        "Would you like to run the following command?",
        "Would you like to send input to the existing terminal?",
    ];
    TITLES.contains(&line)
        || line.starts_with(NETWORK)
        || line.starts_with("Would you like to send input to terminal ")
}

pub(super) const NETWORK: &str = "Do you want to approve network access to \"";

/// From the first title below the transcript on: its cells begin at the left
/// edge, and what the question holds does not.
fn titled(rows: &[String]) -> Option<Dialog> {
    const MARGIN: &str = "  ";
    let cell = |row: &String| !blank(row) && !row.starts_with(MARGIN);
    let from = rows.iter().rposition(cell).map_or(0, |cell| cell + 1);
    let own = |row: &String| {
        row.strip_prefix(MARGIN)
            .is_some_and(|row| is_title(row.trim_end()))
    };
    let top = from + rows[from..].iter().position(own)?;
    let line = |row: &String| match row.strip_prefix(MARGIN) {
        Some(words) if !blank(words) => Line::Words(words.to_owned()),
        _ => Line::Empty,
    };
    let lines = Lines::of(rows[top..].iter().map(line).collect());
    // `[… 37 lines] ^a view all`, in place of the last ones.
    let hides = |line: &String| line.starts_with("[… ") && line.contains(" lines] ");
    Some(Dialog {
        layout: Layout::Titled,
        top,
        hidden: lines.words.last().is_some_and(hides),
        lines,
    })
}

/// The dialog at the end of `rows`, which are those above its choices.
pub(super) fn find(rows: &[String]) -> Option<Dialog> {
    boxed(rows).or_else(|| ruled(rows)).or_else(|| titled(rows))
}

#[cfg(test)]
#[path = "dialog_tests.rs"]
mod tests;
