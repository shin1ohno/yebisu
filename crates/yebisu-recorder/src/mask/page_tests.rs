//! Text and origins, taken from a real emulator.

use super::*;
use alacritty_terminal::index::Line;
use yebisu_recall::tap::{Nothing, Tap};

fn page(cols: u16, rows: u16, bytes: &[u8]) -> Page {
    let mut tap = Tap::new(cols, rows, 0, Nothing).with_origins();
    tap.feed(bytes);
    let mut page = Page::default();
    for line in 0..i32::from(rows) {
        let mut row = Sight::default();
        row.look(&tap.grid()[Line(line)][..], usize::MAX, false);
        page.push_row(&row, 1_000);
    }
    page
}

fn origins(page: &Page, range: Range<usize>) -> Vec<(u64, String)> {
    page.stretches(range)
        .map(|part| (part.origin, part.text.to_owned()))
        .collect()
}

#[test]
fn every_character_knows_its_byte() {
    let page = page(20, 3, "ab\x1b[31mcd\x1b[0m\r\n日本é".as_bytes());
    assert_eq!(page.text, "abcd日本é");
    assert_eq!(
        origins(&page, 0..4),
        [(1_000, "ab".to_owned()), (1_007, "cd".to_owned())]
    );
    assert_eq!(
        origins(&page, 1..3),
        [(1_001, "b".to_owned()), (1_007, "c".to_owned())]
    );
    let row = page.rows[1].range();
    assert_eq!(origins(&page, row), [(1_015, "日本é".to_owned())]);
    // A range inside a character means the whole of it.
    assert_eq!(origins(&page, 5..6), [(1_015, "日".to_owned())]);
    assert_eq!((page.oldest, page.newest), (1_000, 1_023));
}

#[test]
fn lines_join_where_the_terminal_broke_them() {
    let page = page(5, 4, b"0123456789ab\r\ncd");
    let lines: Vec<_> = page
        .lines()
        .map(|rows| page.text[page.bytes_of(&rows)].to_owned())
        .collect();
    assert_eq!(lines[..2], ["0123456789ab", "cd"]);
    assert_eq!(page.line_around(&(6..7)), 0..12);
    assert_eq!(page.line_around(&(12..14)), 12..14);
}

#[test]
fn a_tail_goes_back_to_where_the_line_began() {
    let page = page(8, 6, b"two\r\nwords and more\r\nabcdefghijklmnopqr");
    let tail = page.tail();
    assert_eq!(tail.text, "twowords and moreabcdefghijklmnopqr");
    assert_eq!(
        origins(&tail, 15..19),
        [(1_017, "re".to_owned()), (1_021, "ab".to_owned())]
    );
    assert_eq!((tail.oldest, tail.newest), (1_000, 1_039));
}

#[test]
fn a_dense_row_has_one_piece_between_frames() {
    let dense = |row: &str| is_dense(row.chars());
    assert!(dense("  sk-ant-api03-Zx8  "));
    assert!(dense("│ 8Kx2Vq9Lm4T │ other words here │"));
    assert!(dense("┃ words │ 8Kx2Vq9Lm4T ┃"));
    assert!(dense("█▀▀▀▀▀█ ▄▀ █▀▀▀▀▀█"));
    assert!(!dense("two words"));
    assert!(!dense("│ short │"));
    assert!(!dense(""));
}

#[test]
fn a_fingerprint_changes_with_every_letter() {
    let mark = |bytes: &[u8]| {
        let mut tap = Tap::new(20, 1, 0, Nothing).with_origins();
        tap.feed(bytes);
        let mut row = Sight::default();
        row.look(&tap.grid()[Line(0)][..], usize::MAX, false);
        row.fingerprint.map(|(mark, _)| mark)
    };
    assert_eq!(mark(b""), None);
    let marks = [
        mark(b"a"),
        mark(b"ab"),
        mark(b"abc"),
        mark(b"abc\rx"),
        mark(b"\x1b[1ma"),
        // The clock at the right stays the same; what is left of it grows.
        mark(b"\x1b[1;15H12:03\r$"),
        mark(b"\x1b[1;15H12:03\r$ "),
        mark(b"\x1b[1;15H12:03\r$ a"),
        mark(b"\x1b[1;15H12:03\r$ ab"),
    ];
    for (at, one) in marks.iter().enumerate() {
        assert!(one.is_some() && !marks[..at].contains(one), "{at}");
    }
}

#[test]
fn what_nobody_sees_does_not_part_a_word() {
    let shown = page(40, 1, "ghp_\u{ad}a1B2\u{200b}c3".as_bytes());
    assert_eq!(shown.text, "ghp_a1B2c3");
    let mut text = Page::prose();
    text.push_text("ghp_\u{ad}a1\u{2060}\u{200b}B2\u{feff}", 100);
    assert_eq!(text.text, "ghp_a1B2");
    assert_eq!(
        origins(&text, 2..8),
        [
            (102, "p_".to_owned()),
            (106, "a1".to_owned()),
            (114, "B2".to_owned())
        ]
    );
}
