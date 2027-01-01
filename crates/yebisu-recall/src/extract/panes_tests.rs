use super::{Motion, Panes};
use crate::{
    extract::row::Prints,
    model::Moment,
    tap::{Nothing, Tap},
};

fn rows(tap: &mut Tap<Nothing>, rows: impl Iterator<Item = String>) {
    let screen: Vec<String> = rows.collect();
    tap.feed(format!("\x1b[H{}", screen.join("\r\n")).as_bytes());
}

/// The columns at which each pane begins, and whether it is a spare.
fn read(panes: &mut Panes, tap: &Tap<Nothing>, now: u64) -> Vec<(usize, bool)> {
    let prints = Prints(7);
    let read = panes.read(tap.grid(), &prints, Moment(now), Moment(now));
    read.iter()
        .map(|pane| (pane.cols.start, pane.spare))
        .collect()
}

#[test]
fn a_line_parts_panes_once_one_side_moved_alone() {
    let mut tap = Tap::new(40, 12, 0, Nothing);
    let mut panes = Panes::default();
    let both = |by: usize, other: usize| {
        (0..12).map(move |row| format!("left {:<10}│right {}", row + by, row + other))
    };
    let whole = [(0, false), (0, true), (16, true)];
    rows(&mut tap, both(0, 0));
    assert_eq!(read(&mut panes, &tap, 0), whole);
    // A table scrolls as one.
    rows(&mut tap, both(3, 3));
    assert_eq!(read(&mut panes, &tap, 100), whole);
    rows(&mut tap, both(3, 4));
    assert_eq!(read(&mut panes, &tap, 200), [(0, false), (16, false)]);
    // That stays known while the line stands, and a moment longer.
    rows(&mut tap, (0..12).map(|_| "\x1b[2K".to_owned()));
    assert_eq!(read(&mut panes, &tap, 300), [(0, false)]);
    rows(&mut tap, both(3, 4));
    assert_eq!(read(&mut panes, &tap, 900), [(0, false), (16, false)]);
    panes.forget();
    assert_eq!(read(&mut panes, &tap, 1_000), whole);
}

#[test]
fn a_tree_and_a_short_line_part_nothing() {
    let mut tap = Tap::new(40, 14, 0, Nothing);
    let tree = |row: usize| match row {
        2..11 => format!("src │   ├── file {row}"),
        _ => format!("text of the row {row}"),
    };
    rows(&mut tap, (0..14).map(tree));
    assert_eq!(read(&mut Panes::default(), &tap, 0), [(0, false)]);
}

#[test]
fn a_heading_of_dashes_begins_a_line() {
    let mut tap = Tap::new(40, 14, 0, Nothing);
    let table = |row: usize| match row {
        0 => " name      | state".to_owned(),
        1 => "-----------+------".to_owned(),
        _ => format!(" job {row:<6}| done"),
    };
    rows(&mut tap, (0..14).map(table));
    assert_eq!(
        read(&mut Panes::default(), &tap, 0),
        [(0, false), (0, true), (12, true)]
    );
}

#[test]
fn rows_that_stay_do_not_say_that_a_side_moved() {
    let old = [1, 2, 3, 4, 5, 6];
    let stays = Motion::new(&old, &old, 0);
    let moves = Motion::new(&old, &[2, 3, 4, 5, 6, 9], 0);
    let other = Motion::new(&old, &[1, 2, 3, 4, 5, 9], 0);
    assert!(stays.differs(&moves) && moves.differs(&stays));
    assert!(!stays.differs(&other));
    // Rows that are all alike tell nothing.
    let alike = Motion::new(&[7; 6], &[7; 6], 0);
    assert!(!alike.differs(&stays));
}
