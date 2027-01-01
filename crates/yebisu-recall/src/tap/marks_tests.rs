//! While a mark stays the same, so does what its row shows.

use super::{Mark, Marks, Observer, Op, Tap, noise::Noise, origin};
use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::{Column, Line},
    term::cell::Cell,
};
use std::{cell::RefCell, collections::HashMap, ops::Range};

/// What each mark that was ever seen stood for.
#[derive(Default)]
struct Notes {
    rows: RefCell<HashMap<Mark, String>>,
    kept: RefCell<usize>,
}

impl Notes {
    fn check(&self, grid: &Grid<Cell>, marks: &Marks, when: &str) {
        let mut places = Vec::new();
        for line in 0..grid.screen_lines() as i32 {
            let mark = marks.of(line).unwrap_or_else(|| panic!("no row {line}"));
            places.push(mark.place);
            let row = &grid[Line(line)];
            let printed = marks.printed(line).min(grid.columns());
            let rest = &row[Column(printed)..Column(grid.columns())];
            let blank = |cell: &Cell| {
                matches!(cell.c, ' ' | '\t') && cell.flags.is_empty() && origin(cell).is_none()
            };
            let other = rest.iter().position(|cell| !blank(cell));
            let other = other.map(|at| (at, &rest[at]));
            assert_eq!(other, None, "row {line} after {printed}, {when}");
            let shown = format!("{:?}", &grid[Line(line)][..]);
            match self.rows.borrow_mut().entry(mark) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(shown);
                }
                std::collections::hash_map::Entry::Occupied(entry) => {
                    assert_eq!(entry.get(), &shown, "row {line} changed, {when}");
                    *self.kept.borrow_mut() += 1;
                }
            }
        }
        assert_eq!(marks.of(grid.screen_lines() as i32), None);
        places.sort_unstable();
        assert!(places.iter().copied().eq(0..grid.screen_lines()), "{when}");
    }
}

impl Observer for Notes {
    const OVERWRITE: bool = true;
    const MARKS: bool = true;

    fn before(&mut self, _: Op, _: Range<i32>, _: &Grid<Cell>) {}

    fn before_marked(&mut self, op: Op, _: Range<i32>, grid: &Grid<Cell>, marks: &Marks) {
        self.check(grid, marks, &format!("before {op:?}"));
    }
}

#[test]
fn a_row_with_the_same_mark_is_the_same() {
    let mut kept = 0;
    for seed in super::noise::seeds(300) {
        let mut noise = Noise(seed);
        let (cols, rows) = (2 + noise.below(30) as u16, 1 + noise.below(9) as u16);
        let mut tap = Tap::new(cols, rows, 0, Notes::default());
        if seed % 2 == 0 {
            tap = tap.with_origins();
        }
        for step in 0..60 {
            match noise.below(40) {
                0 => tap.resize(2 + noise.below(30) as u16, 1 + noise.below(9) as u16),
                1 => tap.restart(),
                2..=9 => {
                    let mut out = Vec::new();
                    noise.wrapped(usize::from(cols), usize::from(rows), &mut out);
                    tap.feed(&out);
                }
                _ => tap.feed(&noise.stream(usize::from(cols), usize::from(rows), 12)),
            }
            let when = format!("seed {seed}, step {step}");
            tap.observer().check(tap.grid(), tap.marks(), &when);
        }
        kept += *tap.observer().kept.borrow();
    }
    assert!(kept > 100_000, "{kept}");
}

/// Scrolling moves the marks along: most rows are not looked at again.
#[test]
fn a_mark_moves_with_its_row() {
    let mut tap = Tap::new(20, 5, 0, Notes::default());
    tap.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    let before: Vec<_> = (0..5).map(|line| tap.marks().of(line)).collect();
    tap.feed(b"\r\nsix");
    let after: Vec<_> = (0..5).map(|line| tap.marks().of(line)).collect();
    assert_eq!(before[1..], after[..4]);
    tap.feed(b"\x1b[H\x1bM");
    assert_eq!(
        after[..4],
        (1..5).map(|line| tap.marks().of(line)).collect::<Vec<_>>()
    );
}
