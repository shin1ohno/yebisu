//! The rows of a text as a terminal has them: where a program broke it for
//! lack of room, what stood there, and the spaces that belong to it.
//!
//! A row says nothing of why it ended. What cannot be told from the rows is
//! never guessed: then the break stays in sight.
use std::ops::Range;

/// The most columns that a program may leave free at the end of a row: its
/// margins, bars and frames, and the space it breaks at.
const FREE: usize = 10;
/// A longer run of spaces is told in words, so that it cannot push the end of
/// a row out of sight.
const GAP: usize = 24;

/// The columns `text` takes in a terminal.
pub(super) fn columns(text: &str) -> usize {
    text.chars().map(cells).sum()
}

/// Columns of a character: East Asian wide and emoji take two.
fn cells(c: char) -> usize {
    let wide = matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}'
        | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe6f}'
        | '\u{ff00}'..='\u{ff60}' | '\u{ffe0}'..='\u{ffe6}' | '\u{1f300}'..='\u{1faff}'
        | '\u{20000}'..='\u{3fffd}');
    1 + usize::from(wide)
}

/// Text without white space: the same words at any terminal width.
pub(super) fn squashed<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn first(row: &str) -> &str {
    row.split_whitespace().next().unwrap_or_default()
}

fn last(row: &str) -> &str {
    row.split_whitespace().next_back().unwrap_or_default()
}

/// Whether the row `above` ended by itself in a terminal `width` columns wide:
/// the first word of the next row had room in it.
pub(super) fn ended(above: &str, below: &str, width: usize) -> bool {
    let blank = |row: &str| row.trim().is_empty();
    blank(above) || blank(below) || columns(above) + 1 + columns(first(below)) + FREE <= width
}

/// The rows of a command as one text: a line end where a row ended by itself,
/// and `broken` where the next word may have had no room.
pub(super) fn join(rows: &[String], broken: &str, width: usize) -> String {
    let mut text = rows.first().cloned().unwrap_or_default();
    for pair in rows.windows(2) {
        // A program may set the rest of a row it broke a little further in.
        let rest = pair[1].trim_start();
        // No command begins with these.
        let goes_on = rest.starts_with(['>', '<', '|', '&']);
        let (between, rest) = match ended(&pair[0], &pair[1], width) {
            true => ("\n", pair[1].as_str()),
            false if goes_on => (" ", rest),
            false => (broken, rest),
        };
        text.push_str(between);
        text.push_str(rest);
    }
    text
}

/// What stood between two rows of a sentence or a label that goes on below:
/// a space, nothing between two wide characters, or a line end where nobody
/// can tell: `-v /` and `srv/www` may be one path or two words.
pub(super) fn mend(above: &str, below: &str, width: usize) -> &'static str {
    let wide = |c: char| c >= '\u{2e80}';
    let ends = (above.trim_end().chars().next_back(), below.trim_start());
    let (Some(before), Some(after)) = (ends.0, ends.1.chars().next()) else {
        return " ";
    };
    if wide(before) && wide(after) {
        return "";
    }
    // Programs break a word between its signs, but never between these.
    let holds = before.is_alphanumeric() && !wide(before) || "#&*<=>@^_`~'\"·".contains(before);
    let follows = after != '—' && !wide(after);
    let stops = ",.:;)]".contains(before) && (after.is_alphanumeric() || "`'\"".contains(after));
    // A word that is longer than a row is broken anywhere.
    let long = columns(last(above)) + columns(first(below)) + FREE > width;
    match follows && (holds || stops) && !long {
        true => " ",
        false => "\n",
    }
}

/// The rows of a sentence or a label as one text.
pub(super) fn mended(rows: &[String], width: usize) -> String {
    let mut text = rows.first().cloned().unwrap_or_default();
    for pair in rows.windows(2) {
        text.push_str(mend(&pair[0], &pair[1], width));
        text.push_str(pair[1].trim_start());
    }
    text
}

/// `row` with its long gaps told in words.
pub(super) fn close(row: &str) -> String {
    let mut closed = String::with_capacity(row.len());
    let mut rest = row;
    while let Some(start) = rest.find(' ') {
        let (words, gap) = rest.split_at(start);
        let count = gap.bytes().take_while(|b| *b == b' ').count();
        closed.push_str(words);
        match count > GAP {
            true => closed.push_str(&format!(" ‹{count} spaces› ")),
            false => closed.push_str(&gap[..count]),
        }
        rest = &gap[count..];
    }
    closed.push_str(rest);
    closed
}

/// Rows of a question with the spaces before them and the empty rows among
/// them, as its terminal has them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Written {
    pub(super) rows: Vec<String>,
    /// The width of its terminal.
    pub(super) width: usize,
    /// The program is a known one: the spaces before a row are its own.
    pub(super) exact: bool,
}

impl Written {
    #[cfg(test)]
    pub(crate) fn last(&self) -> Option<&str> {
        self.rows.last().map(String::as_str)
    }

    /// Whether two texts say the same. In terminals of one width they have
    /// the same rows, and a space more makes another command of
    /// `rm -rf ./build`, or puts a line under another `if`. Another width
    /// breaks the rows elsewhere: there the words are left, and the gaps of
    /// two spaces and more.
    pub(crate) fn same(&self, other: &Self) -> bool {
        if self.width == other.width {
            return self.rows == other.rows;
        }
        let gaps = self.exact && other.exact;
        let words = |text: &Self| -> String {
            let of = |row: &String| match gaps {
                true => gapped(row),
                false => squashed([row.as_str()]),
            };
            text.rows.iter().map(of).collect()
        };
        words(self) == words(other)
    }
}

/// A row without its single spaces.
fn gapped(row: &str) -> String {
    let mut text = String::with_capacity(row.len());
    let mut spaces = 0;
    for c in row.chars() {
        if c.is_whitespace() {
            spaces += 1;
            continue;
        }
        if spaces > 1 {
            text.extend(std::iter::repeat_n(' ', spaces));
        }
        spaces = 0;
        text.push(c);
    }
    text
}

/// `range` of the text's lines with the `indents` before them; an empty row
/// for each of `gaps` that names a line of `about` but its first one.
pub(super) fn write(
    lines: &[String],
    indents: &[usize],
    (range, about, gaps): (Range<usize>, &Range<usize>, &[usize]),
) -> Vec<String> {
    let mut rows = Vec::with_capacity(range.len());
    for at in range {
        if at > about.start && about.contains(&at) {
            rows.extend(gaps.iter().filter(|gap| **gap == at).map(|_| String::new()));
        }
        let indent = indents.get(at).copied().unwrap_or_default();
        rows.push(format!("{}{}", " ".repeat(indent), lines[at]));
    }
    rows
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
