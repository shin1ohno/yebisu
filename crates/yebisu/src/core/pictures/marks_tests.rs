use super::*;
use sheprd_terminal::{Emulator, Size};

fn emulator(cols: u16, rows: u16) -> Emulator {
    let size = Size::new(cols, rows).unwrap_or_else(|e| panic!("size: {e}"));
    Emulator::new(size, 100)
}

/// Every digit a mark is made of joins a cell of the pinned emulator without
/// moving its cursor; this fails if a new version gives one a width.
#[test]
fn f39_the_emulator_keeps_a_mark_with_its_cell_and_moves_nothing() {
    let mut emulator = emulator(10, 2);
    emulator.feed(b"a\x1b[31m");
    for id in 0..BASE {
        let id = (id * BASE + id) * BASE + id;
        let mut output = Vec::new();
        write(id, &mut output);
        assert_eq!(output.len(), MARK_BYTES);
        emulator.feed(&output);
        let mut frame = emulator.frame();
        assert_eq!(of(&frame.cells[0].symbol), Some(id));
        assert_eq!(frame.cursor.as_ref().map(|c| (c.x, c.y)), Some((1, 0)));
        let row = take(&mut frame.cells[..10]);
        assert_eq!(row.marks, [(0, id)]);
        assert_eq!(frame.cells[0].symbol, "a");
        emulator.feed(b"\ra");
    }
}

#[test]
fn f39_text_without_a_mark_is_left_alone() {
    let mut emulator = emulator(20, 1);
    let text = "e\u{301} 日本 \u{1f468}\u{200d}\u{1f469} g\u{e0100}";
    emulator.feed(text.as_bytes());
    let mut frame = emulator.frame();
    let before = frame.cells.clone();
    assert_eq!(take(&mut frame.cells), Row::default());
    assert_eq!(frame.cells, before);
}

#[test]
fn f39_placeholder_cells_are_read_and_drawn_blank() {
    let mut emulator = emulator(10, 1);
    emulator.feed(
        "\x1b[38;5;42m\u{10eeee}\u{305}\u{30d}\u{10eeee}\x1b[38;2;1;2;3m\u{10eeee}\u{30e}"
            .as_bytes(),
    );
    let mut frame = emulator.frame();
    let row = take(&mut frame.cells);
    let holder = |column, image, row, col| Holder {
        column,
        image,
        row,
        col,
        high: None,
    };
    assert_eq!(
        row.holders,
        [
            holder(0, 42, Some(0), Some(1)),
            holder(1, 42, None, None),
            holder(2, 0x010203, Some(2), None)
        ]
    );
    assert!(frame.cells.iter().all(|cell| cell.symbol == " "));
    // The table has as many numbers as kitty's file.
    assert_eq!(NUMBERS.iter().map(|(_, count)| count).sum::<u32>(), 297);
    assert_eq!(number('\u{1d244}'), Some(296));
}
