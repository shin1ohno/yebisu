use super::super::test_frames::{cell, page, surface, write};
use super::*;
use sheprd_client::protocol::CursorState;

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

/// Only a lone cell of another ground under a hidden cursor is a caret.
#[test]
fn an_exchanged_cell_is_a_caret_only_alone_under_a_hidden_cursor() {
    let look = |lit: &[usize], visible: bool| {
        let mut frame = page(12, 1, &["$ ab"], (0, 0));
        for &at in lit {
            frame.cells[at].bg = 0x02ff_ffff;
        }
        frame.cursor = Some(CursorState {
            x: 3,
            y: 0,
            visible,
            shape: 0,
        });
        let surface = surface(frame, 1);
        let reader = Reader::new(&surface, &REGION, true).unwrap_or_else(|| panic!("a region"));
        let reversed = |x| reader.cell(x, 0).is_some_and(|cell| cell.style.reversed());
        (0..12).filter(|&x| reversed(x)).collect::<Vec<u16>>()
    };
    assert_eq!(look(&[3], false), [3]);
    assert!(
        look(&[3], true).is_empty(),
        "the cursor itself is the caret"
    );
    assert!(look(&[], false).is_empty(), "nothing is drawn there");
    assert!(
        look(&[2, 3, 4], false).is_empty(),
        "a selection or a menu row"
    );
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
