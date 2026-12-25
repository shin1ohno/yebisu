use super::*;

fn emulator(cols: u16, rows: u16, text: &str) -> Emulator {
    let size = Size::new(cols, rows).unwrap_or_else(|e| panic!("{e}"));
    let mut emulator = Emulator::new(size, CORE_SCROLLBACK_LINES);
    emulator.feed(text.as_bytes());
    emulator
}

#[test]
fn issue_871_every_row_is_read_once_without_the_blank_end() {
    let text = "abcdefghijklm\r\n\r\n日本語\r\nd\r\ne\r\nf\r\ng\r\n\r\n";
    let mut emulator = emulator(10, 4, text);
    assert_eq!(
        text_of(&mut emulator, None, false).as_deref(),
        Some("abcdefghij\nklm\n\n日本語\nd\ne\nf\ng")
    );
    assert_eq!(
        text_of(&mut emulator, None, true).as_deref(),
        Some("abcdefghijklm\n\n日本語\nd\ne\nf\ng")
    );
}

#[test]
fn issue_871_more_than_a_copy_takes_is_refused() {
    let line = "x".repeat(200) + "\r\n";
    let mut emulator = emulator(200, 24, &line.repeat(TEXT_LIMIT / 200 + 100));
    assert_eq!(text_of(&mut emulator, None, false), None);
}

/// The second view of a real Herdr 2 keeps another number of rows above than
/// the drawn one, so the rows that were seen say which row is which.
#[test]
fn issue_1287_a_part_is_found_by_the_rows_that_were_seen() {
    let rows: Vec<String> = ["", "one", "two", "", "two", "end", "$"]
        .iter()
        .map(|row| (*row).to_owned())
        .collect();
    let seen = |(row, text): (u32, &str)| vec![(row, text.to_owned())];
    let found = |from: (u32, &str), to: (u32, &str), drawn| {
        let span = Span {
            from: (from.0, 1),
            to: (to.0, 2),
            head: seen(from),
            tail: seen(to),
            ends: Default::default(),
        };
        place(&rows, &span, drawn).map(|(from, to)| (from.0, to.0))
    };
    // Drawn with a row less above; the same; and with two more.
    assert_eq!(found((0, "one"), (4, "end"), 6), Some((1, 5)));
    assert_eq!(found((1, "one"), (5, "end"), 7), Some((1, 5)));
    assert_eq!(found((3, "one"), (7, "end"), 9), Some((1, 5)));
    // Printed on meanwhile, and drawn with a row more between them.
    assert_eq!(found((0, "one"), (4, "end"), 5), Some((1, 5)));
    assert_eq!(found((1, "one"), (6, "end"), 8), Some((1, 5)));
    // Alike rows: the ones nearest to where they are drawn.
    assert_eq!(found((2, "two"), (5, "end"), 7), Some((2, 5)));
    assert_eq!(found((4, "two"), (5, "end"), 7), Some((4, 5)));
    // Gone, or the wrong way round.
    assert_eq!(found((1, "other"), (5, "end"), 7), None);
    assert_eq!(found((5, "end"), (6, "one"), 7), None);
    let nothing = Span {
        from: (1, 1),
        to: (5, 2),
        head: Vec::new(),
        tail: seen((5, "end")),
        ends: Default::default(),
    };
    assert_eq!(place(&rows, &nothing, 7), None);
}

/// As a real core (0.1.13) attaches, in every way the bytes may be cut.
#[test]
fn issue_871_the_replay_brings_no_rows_of_its_own() {
    let replay =
        "\x1b[!p\x1b[H\x1b[2Jone\r\ntwo\x1b[0m\r\n\n\n\n\x1b[H\x1b[2J\x1b[3g\x1b[Hthree\r\n# ";
    let bytes = replay.as_bytes();
    let read = |parts: &[&[u8]]| {
        let mut emulator = emulator(10, 3, "");
        let mut replayed = Replay::new(3);
        for part in parts {
            emulator.feed(&replayed.next(part));
        }
        emulator.feed(&replayed.rest());
        row_texts(&mut emulator)
    };
    for cut in 0..bytes.len() {
        let (first, second) = bytes.split_at(cut);
        assert_eq!(
            read(&[first, second]),
            ["one", "two", "three", "#", ""],
            "{cut}"
        );
    }
    let each: Vec<_> = bytes.chunks(1).collect();
    assert_eq!(read(&each), ["one", "two", "three", "#", ""]);
    // A terminal without a history, and one that sends no such paint.
    assert_eq!(read(&[b"\x1b[H\x1b[2Jone"]), ["one", "", ""]);
    assert_eq!(read(&[b"one\r\n", b"two"]), ["one", "two", ""]);
}

#[test]
fn issue_1287_a_part_is_cut_at_its_cells() {
    let mut emulator = emulator(6, 2, "a日b\r\n\r\nlonger row\r\nend");
    assert_eq!(
        row_texts(&mut emulator),
        ["a日b", "", "longer", " row", "end"]
    );
    let mut cut = |from, to, join| text_of(&mut emulator, Some((from, to)), join);
    assert_eq!(
        cut((0, 1), (3, 1), false).as_deref(),
        Some("日b\n\nlonger\n r")
    );
    assert_eq!(cut((2, 3), (4, 0), true).as_deref(), Some("ger row\ne"));
    assert_eq!(cut((4, 1), (4, 1), false).as_deref(), Some("n"));
}
