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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Inside one line, which the terminal may have wrapped.
    Line,
    /// Across rows that the program wrapped.
    Wrap,
    /// Across any two rows, one under the other.
    Next,
}

pub fn japanese(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}')
}

fn blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{2500}'..='\u{259f}' | '|')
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
/// frame around both or the edge of the screen.
fn wrapped(above: &str, below: &str, cols: usize) -> bool {
    let cells = |text: &str| text.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
    let framed = |text: &str| text.trim_end().ends_with(['│', '|', '┃', '║']);
    let limit = if framed(above) && framed(below) {
        cells(above.trim_end()).min(cells(below.trim_end())) - 1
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
    whole && cells(text) > 20 && cells(text) + 1 + word + 3 > limit
}

/// The texts that a full-screen program shows side by side, each as a screen
/// of its own: nobody reads a phrase across the line between two of them.
pub fn panes(screen: &Screen) -> Vec<Screen> {
    let cells: Vec<Vec<char>> = screen
        .rows
        .iter()
        .map(|row| {
            let mut cells = Vec::new();
            for c in row.text().chars() {
                match c.width().unwrap_or(0) {
                    // A mark stays with its letter: here, it is left out.
                    0 => {}
                    1 => cells.push(c),
                    // The second cell of a wide character.
                    _ => cells.extend([c, '\0']),
                }
            }
            cells
        })
        .collect();
    let whole = || vec![screen.clone()];
    if !screen.alt {
        return whole();
    }
    // A line divides the screen if it is taller than half of it.
    let run = |col: usize| -> Option<Range<usize>> {
        let is_line = |row: &Vec<char>| row.get(col).is_some_and(|c| "│┃║|├┤┼".contains(*c));
        let mut best = 0..0;
        let mut from = 0;
        for (at, row) in cells.iter().enumerate() {
            if !is_line(row) {
                from = at + 1;
            } else if at + 1 - from > best.len() {
                best = from..at + 1;
            }
        }
        let plain = cells[best.clone()]
            .iter()
            .filter(|row| "│┃║|".contains(row[col]));
        // The branches of a tree are no line.
        let line = plain.count() * 10 >= best.len() * 9;
        (line && best.len() * 2 > cells.len()).then_some(best)
    };
    let text = |rows: &Range<usize>, cols: Range<usize>| {
        let mut rows = cells[rows.clone()].iter();
        let cut = |row: &Vec<char>| {
            let mut cut = row.iter().take(cols.end).skip(cols.start);
            cut.any(|c| !blank(*c) && *c != '\0')
        };
        rows.any(cut)
    };
    let lines: Vec<(usize, Range<usize>)> = (0..screen.cols)
        .filter_map(|col| Some((col, run(col)?)))
        .filter(|(col, rows)| text(rows, 0..*col) && text(rows, col + 1..screen.cols))
        .collect();
    let Some((_, rows)) = lines.first() else {
        return whole();
    };
    let part = |rows: Range<usize>, cols: Range<usize>| Screen {
        cols: cols.len(),
        rows: cells[rows]
            .iter()
            .map(|row| {
                let cut = row.iter().take(cols.end).skip(cols.start);
                Row::Text(cut.filter(|c| **c != '\0').collect())
            })
            .collect(),
        ..screen.clone()
    };
    let mut parts = vec![
        part(0..rows.start, 0..screen.cols),
        part(rows.end..cells.len(), 0..screen.cols),
    ];
    let mut from = 0;
    for to in lines.iter().map(|(col, _)| *col).chain([screen.cols]) {
        parts.push(part(rows.clone(), from..to));
        from = to + 1;
    }
    parts.retain(|part| !part.rows.is_empty());
    parts
}

/// Picks one phrase of 4 to 40 characters.
pub fn pick(screen: &Screen, kind: Kind, want_japanese: bool, dice: &mut Dice) -> Option<String> {
    let rows = &screen.rows;
    if rows.is_empty() {
        return None;
    }
    for _ in 0..40 {
        let phrase = match kind {
            Kind::Line => {
                let mut at = dice.roll(rows.len());
                while at > 0 && rows[at].continues() {
                    at -= 1;
                }
                let mut line = rows[at].text().to_owned();
                while rows.get(at + 1).is_some_and(|row| row.continues()) {
                    at += 1;
                    line.push_str(rows[at].text());
                }
                let chars: Vec<char> = line.chars().collect();
                let from = dice.roll(chars.len());
                let to = (from + 4 + dice.roll(37)).min(chars.len());
                cut(&chars, from, to)
            }
            Kind::Wrap | Kind::Next => {
                let at = dice.roll(rows.len().saturating_sub(1));
                let (above, below) = (
                    rows[at].text(),
                    rows.get(at + 1).map_or("", |row| row.text()),
                );
                let empty = |text: &str| text.chars().all(blank);
                if empty(above)
                    || empty(below)
                    || rows.get(at + 1).is_some_and(|row| row.continues())
                    || (kind == Kind::Wrap && !wrapped(above, below, screen.cols))
                {
                    continue;
                }
                // Frames and blanks at the break do not count as characters.
                let above: Vec<char> = above.trim_end_matches(blank).chars().collect();
                let below: Vec<char> = below.trim_start_matches(blank).chars().collect();
                let length = 4 + dice.roll(37);
                let tail = (1 + dice.roll(length - 1)).min(above.len());
                let head = (length - tail).max(1).min(below.len());
                cut(&above, above.len() - tail, above.len())
                    .zip(cut(&below, 0, head))
                    .map(|(tail, head)| format!("{tail}\n{head}"))
            }
        };
        if let Some(phrase) = phrase.filter(|phrase| worth_searching(phrase, want_japanese)) {
            return Some(phrase);
        }
    }
    None
}
