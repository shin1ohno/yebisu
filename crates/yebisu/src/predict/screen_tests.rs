use super::super::test_frames::{cell, page, surface, write};
use super::*;

const REGION: Region = Region {
    popup: false,
    x: 0,
    y: 0,
    cols: 12,
    rows: 1,
};

fn spacers(reader: &Reader<'_>) -> Vec<u16> {
    (0..12)
        .filter(|&x| reader.cell(x, 0).is_some_and(|cell| cell.spacer))
        .collect()
}

/// Herdr 1's continuation cells carry no `skip`: empty in patches, a blank in
/// full frames. Both read as the second half of the character before them.
#[test]
fn herdr1_continuations_are_spacers() {
    let mut frame = page(12, 1, &[], (0, 0));
    write(&mut frame, (0, 0), "$ 日本 a");
    for (at, symbol) in [(3, ""), (5, " ")] {
        frame.cells[at] = cell(symbol);
    }
    let surface = surface(frame, 1);
    let reader = Reader::new(&surface, &REGION, true).unwrap_or_else(|| panic!("a region"));
    assert_eq!(spacers(&reader), [3, 5]);
    // Without the Herdr 1 reading they are cells of their own.
    let plain = Reader::new(&surface, &REGION, false).unwrap_or_else(|| panic!("a region"));
    assert!(spacers(&plain).is_empty());
}

#[test]
fn herdr2_spacers_come_from_skip() {
    let surface = surface(page(12, 1, &["$ 日本 a"], (0, 0)), 1);
    let reader = Reader::new(&surface, &REGION, false).unwrap_or_else(|| panic!("a region"));
    assert_eq!(spacers(&reader), [3, 5]);
}

#[test]
fn a_region_ends_at_its_own_cells() {
    let region = Region {
        popup: false,
        x: 3,
        y: 2,
        cols: 4,
        rows: 2,
    };
    assert_eq!(region.global(0, 0), Some((3, 2)));
    assert_eq!(region.global(3, 1), Some((6, 3)));
    assert_eq!(region.global(4, 0), None);
    assert_eq!(region.global(0, 2), None);
}
