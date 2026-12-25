//! For tests: everything an emulator remembers, to tell two of them apart.

use super::{Observer, Shadow, Tap};
use alacritty_terminal::{
    grid::{Cursor, Dimensions, Grid},
    index::Line,
    term::{TermMode, cell::Cell},
};

/// Every cell and cursor in full, and what `Tap` mirrors.
#[derive(Debug, PartialEq)]
pub(crate) struct State {
    primary: Vec<String>,
    alternate: Option<Vec<String>>,
    mirrored: String,
    mode: TermMode,
    style: String,
    colors: Vec<String>,
    unfinished: Vec<u8>,
}

fn cell(cell: &Cell) -> String {
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        cell.c,
        cell.fg,
        cell.bg,
        cell.flags,
        cell.zerowidth().unwrap_or(&[]),
        cell.underline_color(),
        cell.hyperlink(),
    )
}

fn cursor(name: &str, cursor: &Cursor<Cell>) -> String {
    format!(
        "{name} {:?} {} {} {:?}",
        cursor.point,
        cursor.input_needs_wrap,
        cell(&cursor.template),
        cursor.charsets
    )
}

fn grid(grid: &Grid<Cell>) -> Vec<String> {
    let mut state = vec![
        cursor("cursor", &grid.cursor),
        cursor("saved", &grid.saved_cursor),
    ];
    for line in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
        let cells = grid[Line(line)][..].iter().map(cell).collect::<Vec<_>>();
        state.push(format!("{line}: {}", cells.join("|")));
    }
    state
}

/// The parts of the mirrored state that are compared as they are. A saved
/// cursor can be written down in two ways.
fn plain(shadow: &Shadow) -> String {
    format!(
        "{:?}",
        (
            &shadow.region,
            &shadow.tabs,
            shadow.charset,
            &shadow.title,
            &shadow.titles,
            shadow.preceding,
            shadow.shares_cursor,
        )
    )
}

pub(crate) fn state<O: Observer>(tap: &mut Tap<O>) -> State {
    let alternate = tap.alternate().then(|| grid(tap.grid()));
    let mut primary = tap.with_primary(grid);
    let shadow = tap.shadow();
    if alternate.is_none() {
        primary.push(cursor("hidden", &shadow.alt_saved));
    }
    State {
        primary,
        alternate,
        mirrored: plain(shadow),
        mode: *tap.term().mode(),
        style: format!("{:?}", tap.term().cursor_style()),
        colors: (0..269)
            .map(|index| format!("{:?}", tap.term().colors()[index]))
            .collect(),
        unfinished: tap.unfinished(),
    }
}

/// Panics with the first row that differs.
pub(crate) fn assert_same<A: Observer, B: Observer>(a: &mut Tap<A>, b: &mut Tap<B>, when: &str) {
    let (a, b) = (state(a), state(b));
    if a == b {
        return;
    }
    for (a, b) in a.primary.iter().zip(&b.primary) {
        assert_eq!(a, b, "primary {when}");
    }
    if let (Some(a), Some(b)) = (&a.alternate, &b.alternate) {
        for (a, b) in a.iter().zip(b) {
            assert_eq!(a, b, "alternate {when}");
        }
    }
    assert_eq!(a, b, "{when}");
}
