use super::*;
use crate::find::rows::text;
use sheprd_terminal::{Emulator, Scroll};

/// As herdr-core 0.1.13 attaches a terminal of three rows.
const PAINT: &[u8] =
    b"\x1b[!p\x1b[?1l\x1b[H\x1b[2Jone\r\ntwo\x1b[0m\r\n\n\n\n\x1b[H\x1b[2J\x1b[3g\x1b[Hthree\r\n# ";

fn size() -> Size {
    Size::new(10, 3).unwrap_or_else(|e| panic!("{e}"))
}

/// Every row `parts` leave, history first; `pause` says nothing more comes
/// after each.
fn read(parts: &[&[u8]], pause: bool) -> Vec<String> {
    let mut emulator = Emulator::new(size(), 100);
    let mut replay = Replay::new(size());
    for part in parts {
        emulator.feed(&replay.next(part));
        if pause {
            emulator.feed(&replay.rest());
        }
    }
    emulator.feed(&replay.rest());
    emulator.scroll(Scroll::Top);
    let mut rows = Vec::new();
    loop {
        let metrics = emulator.scroll_metrics();
        let frame = emulator.frame();
        let mut lines = frame.cells.chunks(usize::from(frame.width));
        if metrics.offset == 0 {
            rows.extend(lines.map(text));
            return rows;
        }
        rows.extend(lines.next().map(text));
        emulator.scroll(Scroll::Lines(-1));
    }
}

#[test]
fn issue_871_the_replay_brings_no_rows_of_its_own() {
    let rows = ["one", "two", "three", "#", ""];
    for cut in 0..PAINT.len() {
        let (first, second) = PAINT.split_at(cut);
        assert_eq!(read(&[first, second], false), rows, "{cut}");
    }
    let each: Vec<_> = PAINT.chunks(1).collect();
    assert_eq!(read(&each, false), rows);
}

#[test]
fn issue_871_what_is_the_programs_stays() {
    // No history, and no such paint at all.
    assert_eq!(read(&[b"\x1b[H\x1b[2Jone"], false), ["one", "", ""]);
    assert_eq!(read(&[b"one\r\n", b"two"], false), ["one", "two", ""]);
    // A pause gives out what was held back, and loses nothing.
    let live: [&[u8]; 4] = [b"\x1b[H\x1b[2Jone\r\n", b"\x1b", b"[2", b"Jtwo"];
    assert_eq!(read(&live, true), read(&live, false));
    assert_eq!(read(&[b"a\r\n\n", b"b"], true), ["a", "", "b"]);
    // The program clears its own screen, long after the paint.
    let program = [PAINT, b"\r\nx\r\n", CLEAR, b"new"];
    let plain = ["one", "two", "three", "#", "x", "new", "", ""];
    assert_eq!(read(&program, false), plain);
    let late = [&[b' '; PREFACE + 1], CLEAR].concat();
    assert_eq!(Replay::new(size()).next(&late), late);
}

/// Once somebody types, a line break at the end of an output is no longer
/// held back, and what was held comes first.
#[test]
fn issue_871_an_answer_to_typing_comes_whole() {
    let mut replay = Replay::new(size());
    assert_eq!(replay.next(CLEAR), b"");
    assert_eq!(replay.next(b"$ \n"), b"$ ");
    replay.over();
    assert_eq!(replay.next(b"one\r\n"), b"\none\r\n");
    assert_eq!(replay.next(b"two\r\n"), b"two\r\n");
    assert_eq!(replay.rest(), b"");
}
