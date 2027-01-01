//! Texts that a full-screen program shows side by side: panes of tmux, split
//! windows of vim. A person reads one after the other, and so they are written:
//! a sentence that is wrapped inside its pane stays whole, and what changes in
//! one pane does not write its neighbour again.
//!
//! The columns of a table have the same lines between them, and there a person
//! reads across. No drawing tells the two apart, but time does: panes scroll on
//! their own, columns never. Until that was seen, a screen is read both ways:
//! its rows whole, and what a line parts only where a text runs on in the row
//! below.

use super::row::{Prints, frames};
use crate::model::Moment;
use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::Line,
    term::cell::Cell,
};
use std::ops::Range;

/// Rows that a line between two panes has at least, also as a part of the
/// height; a shorter one belongs to a drawing.
const SHORTEST: usize = 8;
const SHORTEST_PART: usize = 3;
/// Rows of a pane that must have text.
const INHABITED: usize = 2;
/// Splits inside splits, and lines that are looked at.
const DEEPEST: usize = 6;
const LINES: usize = 16;
/// Rows that must have moved on one side of a line and not on the other.
const MOVED: usize = 3;
/// Rows of the same words that may be one row that moved.
const TWINS: usize = 4;
/// A line that a program draws again is gone for less than this.
const GONE_MS: u64 = 1_000;

/// A part of the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    rows: Range<usize>,
    cols: Range<usize>,
}

/// A part of the screen that is read on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pane {
    pub rows: Range<usize>,
    pub cols: Range<usize>,
    /// Its rows are read as parts of whole rows too.
    pub spare: bool,
}

/// What stands beside a line: the fingerprint of each row's part.
struct Sides {
    line: Part,
    /// The part that the line stands in.
    part: Part,
    /// Everything on the left and right of it, then only up to the next line.
    prints: [Vec<u64>; 4],
}

/// The lines of the screen, and which of them part panes for sure.
#[derive(Default)]
pub(super) struct Panes {
    /// Lines with panes that moved, and when each was seen last.
    proven: Vec<(Part, Moment)>,
    seen: Vec<Sides>,
    /// When the screen was read last.
    read: Moment,
}

impl Panes {
    /// The screen in reading order. Most screens are one pane. What was read before
    /// stood until `looked`.
    pub fn read(
        &mut self,
        grid: &Grid<Cell>,
        prints: &Prints,
        looked: Moment,
        now: Moment,
    ) -> Vec<Pane> {
        let before = std::mem::replace(&mut self.read, now);
        for (_, seen) in self.proven.iter_mut().filter(|(_, seen)| *seen == before) {
            *seen = looked.max(before);
        }
        let whole = Part {
            rows: 0..grid.screen_lines(),
            cols: 0..grid.columns(),
        };
        let mut look = Look {
            grid,
            prints,
            now,
            old: std::mem::take(&mut self.seen),
            seen: Vec::new(),
            proven: std::mem::take(&mut self.proven),
            panes: Vec::new(),
        };
        look.split(whole, 0, false);
        self.seen = look.seen;
        self.proven = look.proven;
        self.proven.retain(|(_, seen)| now.since(*seen) < GONE_MS);
        look.panes
    }

    /// Another screen shows: nothing is known about its lines.
    pub fn forget(&mut self) {
        self.proven.clear();
        self.seen.clear();
    }
}

struct Look<'a> {
    grid: &'a Grid<Cell>,
    prints: &'a Prints,
    now: Moment,
    old: Vec<Sides>,
    seen: Vec<Sides>,
    proven: Vec<(Part, Moment)>,
    panes: Vec<Pane>,
}

impl Look<'_> {
    fn split(&mut self, part: Part, depth: usize, spare: bool) {
        if part.rows.is_empty() || part.cols.is_empty() {
            return;
        }
        let border = (depth < DEEPEST)
            .then(|| self.border(&part, spare))
            .flatten();
        let whole = Pane {
            rows: part.rows.clone(),
            cols: part.cols.clone(),
            spare,
        };
        let Some((border, proven)) = border else {
            self.panes.push(whole);
            return;
        };
        let piece = |rows, cols| Part { rows, cols };
        let (rows, cols) = (part.rows, part.cols);
        let left = piece(border.rows.clone(), cols.start..border.cols.start);
        let right = piece(border.rows.clone(), border.cols.end..cols.end);
        if proven {
            self.split(
                piece(rows.start..border.rows.start, cols.clone()),
                depth + 1,
                spare,
            );
            self.split(left, depth + 1, spare);
            self.split(right, depth + 1, spare);
            self.split(piece(border.rows.end..rows.end, cols), depth + 1, spare);
        } else {
            if !spare {
                self.panes.push(whole);
            }
            self.split(left, depth + 1, true);
            self.split(right, depth + 1, true);
        }
    }

    /// The line to split a part at, and whether it parts panes for sure. Those
    /// go first, then the longest.
    fn border(&mut self, part: &Part, spare: bool) -> Option<(Part, bool)> {
        let lines = lines(self.grid, part);
        let mut best: Option<(Part, bool)> = None;
        for (at, line) in lines.iter().enumerate() {
            let same = |other: &&Part| other.rows == line.rows;
            let left = lines[..at].iter().rev().find(same);
            let right = lines[at + 1..].iter().find(same);
            // What is read as a whole anyway needs no proof.
            let proven = !spare && {
                let left = left.map_or(part.cols.start, |left| left.cols.end);
                let right = right.map_or(part.cols.end, |right| right.cols.start);
                self.prove(
                    part,
                    line,
                    [
                        part.cols.start..line.cols.start,
                        line.cols.end..part.cols.end,
                        left..line.cols.start,
                        line.cols.end..right,
                    ],
                )
            };
            let rank = (proven, line.rows.len());
            if best
                .as_ref()
                .is_none_or(|(best, proven)| (*proven, best.rows.len()) < rank)
            {
                best = Some((line.clone(), proven));
            }
        }
        best
    }

    /// Whether the two sides of a line were seen to move on their own.
    fn prove(&mut self, part: &Part, line: &Part, sides: [Range<usize>; 4]) -> bool {
        if let Some((_, seen)) = self.proven.iter_mut().find(|(proven, _)| proven == line) {
            *seen = self.now;
            return true;
        }
        let prints = sides.map(|cols| {
            line.rows
                .clone()
                .map(|at| self.prints.of(row(self.grid, at, &cols)))
                .collect::<Vec<u64>>()
        });
        let blank = self.prints.of(&[]);
        let proven = self
            .old
            .iter()
            .find(|old| old.line == *line && old.part == *part)
            .is_some_and(|old| {
                old.prints != prints
                    && [(0, 1), (2, 3)].into_iter().any(|(left, right)| {
                        let left = Motion::new(&old.prints[left], &prints[left], blank);
                        let right = Motion::new(&old.prints[right], &prints[right], blank);
                        left.differs(&right)
                    })
            });
        if proven {
            self.proven.push((line.clone(), self.now));
        } else {
            self.seen.push(Sides {
                line: line.clone(),
                part: part.clone(),
                prints,
            });
        }
        proven
    }
}

/// How the rows of one side moved since the last look.
struct Motion {
    /// For each number of rows: how many moved so far.
    moved: Vec<(i32, usize)>,
}

impl Motion {
    fn new(old: &[u64], new: &[u64], blank: u64) -> Self {
        let mut places: Vec<(u64, usize)> = old
            .iter()
            .enumerate()
            .filter(|(_, print)| **print != blank)
            .map(|(at, print)| (*print, at))
            .collect();
        places.sort_unstable();
        let mut moves: Vec<i32> = Vec::new();
        for (at, print) in new.iter().enumerate() {
            let first = places.partition_point(|(other, _)| other < print);
            let twins = places[first..]
                .iter()
                .take_while(|(other, _)| other == print);
            moves.extend(twins.take(TWINS).map(|(_, from)| at as i32 - *from as i32));
        }
        moves.sort_unstable();
        let mut moved: Vec<(i32, usize)> = Vec::new();
        for by in moves {
            match moved.last_mut().filter(|(last, _)| *last == by) {
                Some((_, count)) => *count += 1,
                None => moved.push((by, 1)),
            }
        }
        Self { moved }
    }

    fn by(&self, rows: i32) -> usize {
        let at = self.moved.binary_search_by_key(&rows, |(by, _)| *by);
        at.map_or(0, |at| self.moved[at].1)
    }

    fn most(&self) -> i32 {
        let most = self.moved.iter().max_by_key(|(_, count)| *count);
        most.map_or(0, |(by, _)| *by)
    }

    /// Both sides moved, or stood, in a way that the other did not.
    fn differs(&self, other: &Self) -> bool {
        let (mine, others) = (self.most(), other.most());
        mine != others
            && self.by(mine) >= self.by(others) + MOVED
            && other.by(others) >= other.by(mine) + MOVED
    }
}

fn row<'a>(grid: &'a Grid<Cell>, at: usize, cols: &Range<usize>) -> &'a [Cell] {
    grid[Line(at as i32)][..].get(cols.clone()).unwrap_or(&[])
}

/// A vertical line, or where another one meets it.
fn is_vertical(c: char) -> bool {
    is_plain(c) || matches!(c, '├' | '┤' | '┼' | '┣' | '┫' | '╋' | '╠' | '╣' | '╬')
}

fn is_plain(c: char) -> bool {
    matches!(c, '│' | '┃' | '║' | '|')
}

/// Whether a line in this column is as long as its place allows: it reaches
/// the edge (but for a title or a status row) or another line. The branches of
/// a tree look like lines too, but hang in the middle of the text.
fn is_border(grid: &Grid<Cell>, part: &Part, line: &Part) -> bool {
    let col = &line.cols;
    let char_at = |at: usize| row(grid, at, col).first().map_or(' ', |cell| cell.c);
    let meets = |at: usize| matches!(char_at(at), '\u{2500}'..='\u{257f}' | '+');
    let plain = line.rows.clone().filter(|at| is_plain(char_at(*at)));
    plain.count() * 5 >= line.rows.len() * 4
        && (line.rows.start <= part.rows.start + 1 || meets(line.rows.start - 1))
        && (line.rows.end + 2 >= part.rows.end || meets(line.rows.end))
}

/// The lines inside a part with text on both sides, from left to right.
fn lines(grid: &Grid<Cell>, part: &Part) -> Vec<Part> {
    let width = part.cols.len();
    let shortest = SHORTEST.max(part.rows.len() / SHORTEST_PART);
    if width < 3 || part.rows.len() < shortest {
        return Vec::new();
    }
    // A line has a place in every `shortest`-th row. Most screens have none, and
    // this is asked at every look.
    let mut cols: Vec<usize> = Vec::new();
    for at in part.rows.clone().skip(shortest - 1).step_by(shortest) {
        let cells = row(grid, at, &part.cols).iter().zip(part.cols.clone());
        cols.extend(
            cells
                .filter(|(cell, _)| is_vertical(cell.c))
                .map(|(_, col)| col),
        );
    }
    cols.sort_unstable();
    cols.dedup();
    let mut lines: Vec<Part> = Vec::new();
    for col in cols {
        let cols = col..col + 1;
        let is_line = |at: usize| {
            row(grid, at, &cols)
                .first()
                .is_some_and(|cell| is_vertical(cell.c))
        };
        let mut start = part.rows.start;
        for end in part.rows.start..=part.rows.end {
            if end < part.rows.end && is_line(end) {
                continue;
            }
            if end - start >= shortest {
                let cols = cols.clone();
                lines.push(Part {
                    rows: start..end,
                    cols,
                });
            }
            start = end + 1;
        }
    }
    lines.retain(|line| is_border(grid, part, line));
    lines.sort_unstable_by_key(|line| (line.cols.start, line.rows.start));
    // Two boxes that touch have a line each.
    lines.dedup_by(|next, line| {
        let touch = next.rows == line.rows && next.cols.start == line.cols.end;
        if touch {
            line.cols.end = next.cols.end;
        }
        touch
    });
    let texts = |rows: &Range<usize>, cols: Range<usize>| {
        rows.clone()
            .filter(|at| row(grid, *at, &cols).iter().any(|cell| !frames(cell.c)))
            .take(INHABITED)
            .count()
            == INHABITED
    };
    lines.retain(|line| {
        texts(&line.rows, part.cols.start..line.cols.start)
            && texts(&line.rows, line.cols.end..part.cols.end)
    });
    lines.truncate(LINES);
    lines
}

#[cfg(test)]
#[path = "panes_tests.rs"]
mod tests;
