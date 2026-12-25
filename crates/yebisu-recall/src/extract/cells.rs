//! Tables that a program prints between other text: a sentence too long for
//! its column goes on in the row below, inside the column. Whole rows are
//! written as they stand; what runs on is then written once more by itself, so
//! that it can be found as it reads. In full-screen programs [`super::panes`]
//! does the same while the text is on the screen.

use super::{
    Line,
    chain::Item,
    row::{frames, is_full},
};
use unicode_width::UnicodeWidthChar;

/// Text narrower than this is not broken, but listed.
const NARROWEST: usize = 6;
/// A table without blanks is a list of values, unless it has very few rows
/// between two lines.
const FEW: usize = 5;

fn is_bar(c: char) -> bool {
    matches!(c, '│' | '┃' | '║' | '|')
}

/// The columns of the bars in a row, and what stands between them.
fn cut(text: &str) -> (Vec<usize>, Vec<&str>) {
    let (mut bars, mut cells) = (Vec::new(), Vec::new());
    let (mut col, mut from) = (0, 0);
    for (at, c) in text.char_indices() {
        if is_bar(c) {
            bars.push(col);
            cells.push(&text[from..at]);
            from = at + c.len_utf8();
        }
        col += c.width().unwrap_or(0);
    }
    cells.push(&text[from..]);
    (bars, cells)
}

fn is_blank(cell: &str) -> bool {
    cell.chars().all(frames)
}

fn width(text: &str) -> usize {
    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// Whether the word that begins `below` did not fit into `above`.
fn runs_on(above: &str, below: &str, column: usize) -> bool {
    let text = above.trim_end_matches(frames);
    let word = below.trim_start_matches(frames);
    let word = word.split(frames).next().unwrap_or_default();
    let narrow = width(text.trim_start_matches(frames)) < NARROWEST;
    !narrow && !word.is_empty() && is_full(width(text), width(word), column)
}

/// Hands out what runs on inside the columns of tables among written rows;
/// `joins` tells for each whether the next one stood directly below it.
pub(super) fn leave(items: &[Item], joins: &[bool], sink: &mut impl FnMut(Line)) {
    let mut from = 0;
    while from < items.len() {
        let mut to = from + 1;
        if items[from].table && items[from].row.text.contains(is_bar) {
            let (bars, first) = cut(&items[from].row.text);
            let mut rows = vec![first];
            while to < items.len() && joins[to - 1] {
                let (others, cells) = cut(&items[to].row.text);
                if others != bars {
                    break;
                }
                rows.push(cells);
                to += 1;
            }
            table(&items[from..to], &bars, &rows, sink);
        }
        from = to;
    }
}

fn table(items: &[Item], bars: &[usize], rows: &[Vec<&str>], sink: &mut impl FnMut(Line)) {
    // The next row goes on where this one is cut: then not every column has
    // text in both.
    let goes_on = |at: usize| {
        let mut columns = rows[at].iter().zip(&rows[at + 1]);
        rows.len() <= FEW || columns.any(|(above, below)| is_blank(above) != is_blank(below))
    };
    for column in 1..bars.len() {
        let wide = bars[column] - bars[column - 1] - 1;
        let joins = |at: usize| {
            at + 1 < rows.len()
                && goes_on(at)
                && runs_on(rows[at][column], rows[at + 1][column], wide)
        };
        for (at, item) in items.iter().enumerate() {
            let (above, below) = (at > 0 && joins(at - 1), joins(at));
            if above || below {
                sink(Line {
                    place: item.place,
                    until: item.until,
                    text: rows[at][column].trim_matches(frames).to_owned(),
                    joins_next: below,
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod tests;
