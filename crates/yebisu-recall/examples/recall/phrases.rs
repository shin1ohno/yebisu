//! Phrases a person might remember, taken from the other emulator's screens.

use super::capture::{Row, Screen};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

/// A small deterministic generator, so a score can be repeated.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides.max(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Inside one line, which the terminal may have wrapped, and inside its
    /// pane or its column of a table.
    Line,
    /// On one row, but over a line between two columns. A person reads a table
    /// so, and never two panes; which of them it is, the reader of a score
    /// must know.
    Across,
    /// Across rows that the program wrapped, typed on one line.
    Wrap,
    /// Across any two rows, one under the other.
    Next,
    /// It begins with the asterisk of a row that is found without it: a spinner
    /// turns through that sign, and the row is not written again for it.
    Bullet,
}

pub fn japanese(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}')
}

/// What nobody types: blanks and drawn lines. `|` and `>` are typed, wherever
/// a program wrapped its line.
fn blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{2500}'..='\u{259f}')
}

/// A line between two columns.
fn divides(c: char) -> bool {
    "│┃║|├┤┼".contains(c)
}

/// Two rows of one text as a person types them: on one line, with a blank
/// between words, and none where Japanese goes on.
pub fn typed(above: &str, below: &str) -> String {
    let (above, below) = (
        above.trim_end_matches(blank),
        below.trim_start_matches(blank),
    );
    let glued = above.ends_with(japanese) || below.starts_with(japanese);
    format!("{above}{}{below}", if glued { "" } else { " " })
}

/// A cut here would take a mark from its letter.
fn mark(c: char) -> bool {
    c.width() == Some(0) || matches!(c, '\u{ff9e}' | '\u{ff9f}' | '\u{309b}' | '\u{309c}')
}

fn worth_searching(phrase: &str, want_japanese: bool) -> bool {
    phrase.chars().filter(|c| !blank(*c)).count() >= 4
        && phrase.chars().any(char::is_alphanumeric)
        && phrase.chars().any(japanese) == want_japanese
}

fn cut(chars: &[char], from: usize, to: usize) -> Option<String> {
    if from >= to
        || chars.get(from).is_some_and(|c| mark(*c))
        || chars.get(to).is_some_and(|c| mark(*c))
    {
        return None;
    }
    Some(chars.get(from..to)?.iter().collect())
}

/// Whether the word that begins `below` did not fit behind `above`, by the
/// frame around both or the edge of the screen. What is not wider than `least`
/// is a value in a list.
pub fn wrapped(above: &str, below: &str, cols: usize, least: usize) -> bool {
    let cells = |text: &str| text.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
    let framed = |text: &str| text.trim_end().ends_with(['│', '|', '┃', '║']);
    let (end, other) = (cells(above.trim_end()), cells(below.trim_end()));
    // The side of a frame is straight.
    let limit = if framed(above) && framed(below) && end == other {
        end - 1
    } else {
        cols
    };
    let text = above.trim_end_matches(blank);
    let word: String = below
        .trim_start_matches(blank)
        .chars()
        .take_while(|c| !blank(*c))
        .collect();
    // A word longer than the whole row is broken where the row ends.
    let word = cells(&word).min(limit / 2);
    // herdr-core joins the rows that a terminal wrapped.
    let whole = cells(above) <= cols;
    whole && cells(text) > least && cells(text) + 1 + word + 3 > limit
}

/// Text in a pane is wider than this, and in the cell of a table than that.
pub const WIDE: usize = 20;
pub const CELL: usize = 6;

/// The lines of a screen, each whole although the terminal wrapped it.
pub fn lines(screen: &Screen) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for row in &screen.rows {
        match lines.last_mut().filter(|_| row.continues()) {
            Some(line) => line.push_str(row.text()),
            None => lines.push(row.text().to_owned()),
        }
    }
    lines
}

/// The columns of tables on the normal screen, where a cell holds more than
/// fits: then another cell of the next row is empty.
pub fn columns(screen: &Screen) -> Vec<Screen> {
    let mut parts = Vec::new();
    if screen.alt {
        return parts;
    }
    let bars = |row: &Row| -> Vec<usize> {
        let mut col = 0;
        let mut bars = Vec::new();
        for c in row.text().chars() {
            if "│┃║|".contains(c) {
                bars.push(col);
            }
            col += c.width().unwrap_or(0);
        }
        bars
    };
    let cells =
        |row: &Row| -> Vec<String> { row.text().split(divides).map(str::to_owned).collect() };
    for pair in screen.rows.windows(2) {
        let cols = bars(&pair[0]);
        if cols.len() < 3 || cols != bars(&pair[1]) {
            continue;
        }
        let (above, below) = (cells(&pair[0]), cells(&pair[1]));
        let empty = |text: &String| text.chars().all(blank);
        if above.iter().zip(&below).all(|(a, b)| empty(a) == empty(b)) {
            continue;
        }
        for (at, pair) in above.iter().zip(&below).enumerate().skip(1) {
            if let (Some(from), Some(to)) = (cols.get(at - 1), cols.get(at)) {
                parts.push(Screen {
                    cols: to - from - 1,
                    rows: vec![Row::Text(pair.0.clone()), Row::Text(pair.1.clone())],
                    ..screen.clone()
                });
            }
        }
    }
    parts
}

/// The rows of a screen as cells: `\0` is the second one of a wide character.
type Cells = Vec<Vec<char>>;

/// A line between two texts has this many rows at least.
const LINE: usize = 8;
/// Splits inside splits.
const DEEPEST: usize = 6;

/// The texts that a full-screen program shows side by side, each as a screen
/// of its own; the whole screen if no line divides it.
pub fn panes(screen: &Screen) -> Vec<Screen> {
    if !screen.alt {
        return vec![screen.clone()];
    }
    let cells = |row: &Row| {
        let mut cells = Vec::new();
        for c in row.text().chars() {
            match c.width().unwrap_or(0) {
                // A mark stays with its letter: here, it is left out.
                0 => {}
                1 => cells.push(c),
                _ => cells.extend([c, '\0']),
            }
        }
        cells
    };
    let mut rows: Cells = screen.rows.iter().map(cells).collect();
    // A row that herdr-core joined is longer than the screen.
    let longest = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = screen.cols.max(longest);
    rows.iter_mut().for_each(|row| row.resize(width, ' '));
    let mut parts = Vec::new();
    split(rows, DEEPEST, &mut parts);
    if parts.len() == 1 {
        return vec![screen.clone()];
    }
    let part = |cells: &Cells| Screen {
        cols: cells.first().map_or(0, Vec::len),
        rows: cells
            .iter()
            .map(|row| {
                let text: String = row.iter().filter(|c| **c != '\0').collect();
                Row::Text(text.trim_end().to_owned())
            })
            .collect(),
        ..screen.clone()
    };
    parts.iter().map(part).collect()
}

/// Splits at the tallest line, and then every part again.
fn split(cells: Cells, depth: usize, parts: &mut Vec<Cells>) {
    let line = (0..cells.first().map_or(0, Vec::len))
        .filter_map(|col| Some((line(&cells, col)?, col)))
        .max_by_key(|(rows, col)| (rows.len(), usize::MAX - col));
    let Some((rows, col)) = line.filter(|_| depth > 0) else {
        parts.push(cells);
        return;
    };
    let cut = |rows: Range<usize>, cols: Range<usize>| -> Cells {
        let rows = cells[rows].iter();
        rows.map(|row| row[cols.clone()].to_vec()).collect()
    };
    let cols = cells[0].len();
    for part in [
        cut(0..rows.start, 0..cols),
        cut(rows.clone(), 0..col),
        cut(rows.clone(), col + 1..cols),
        cut(rows.end..cells.len(), 0..cols),
    ] {
        if !part.is_empty() {
            split(part, depth - 1, parts);
        }
    }
}

/// The rows of the tallest line in a column, with text on both sides.
fn line(cells: &Cells, col: usize) -> Option<Range<usize>> {
    let mut best = 0..0;
    let mut from = 0;
    for (at, row) in cells.iter().enumerate() {
        if !divides(row[col]) {
            from = at + 1;
        } else if at + 1 - from > best.len() {
            best = from..at + 1;
        }
    }
    let rows = &cells[best.clone()];
    // The branches of a tree are no line.
    let plain = rows.iter().filter(|row| "│┃║|".contains(row[col]));
    let text = |cols: Range<usize>| {
        let mut rows = rows.iter();
        rows.any(|row| row[cols.clone()].iter().any(|c| !blank(*c) && *c != '\0'))
    };
    (best.len() >= LINE
        && plain.count() * 10 >= best.len() * 9
        && text(0..col)
        && text(col + 1..cells[0].len()))
    .then_some(best)
}

/// Picks one phrase of 4 to 40 characters.
pub fn pick(screen: &Screen, kind: Kind, want_japanese: bool, dice: &mut Dice) -> Option<String> {
    let rows = &screen.rows;
    let lines = match kind {
        Kind::Line | Kind::Across => lines(screen),
        Kind::Wrap | Kind::Next | Kind::Bullet => Vec::new(),
    };
    for _ in 0..40 {
        let phrase = match kind {
            Kind::Line | Kind::Across => {
                let line = lines.get(dice.roll(lines.len()))?;
                let chars: Vec<char> = line.chars().collect();
                let from = dice.roll(chars.len());
                let to = (from + 4 + dice.roll(37)).min(chars.len());
                let across = |phrase: &String| {
                    let text = |c: char| !blank(c) && !divides(c);
                    let mut parts = phrase.split(divides);
                    parts.next().is_some_and(|first| first.contains(text))
                        && parts.any(|part| part.contains(text))
                };
                cut(&chars, from, to).filter(|phrase| kind == Kind::Line || across(phrase))
            }
            Kind::Wrap | Kind::Next | Kind::Bullet => {
                let at = dice.roll(rows.len().saturating_sub(1));
                let (above, below) = (rows.get(at)?.text(), rows.get(at + 1)?.text());
                let empty = |text: &str| text.chars().all(blank);
                if empty(above)
                    || empty(below)
                    || rows[at + 1].continues()
                    || (kind == Kind::Wrap && !wrapped(above, below, screen.cols, WIDE))
                {
                    continue;
                }
                let above: Vec<char> = above.trim_end_matches(blank).chars().collect();
                let below: Vec<char> = below.trim_start_matches(blank).chars().collect();
                let length = 4 + dice.roll(37);
                let tail = (1 + dice.roll(length - 1)).min(above.len());
                let head = (length - tail).max(1).min(below.len());
                cut(&above, above.len() - tail, above.len())
                    .zip(cut(&below, 0, head))
                    .map(|(tail, head)| typed(&tail, &head))
            }
        };
        if let Some(phrase) = phrase.filter(|phrase| worth_searching(phrase, want_japanese)) {
            return Some(phrase);
        }
    }
    None
}
