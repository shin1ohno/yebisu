use super::*;

fn rows(screen: &mut Screen) -> Vec<String> {
    let mut rows = screen.rows();
    while rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    rows
}

#[test]
fn a_screen_is_read_without_blanks() {
    let mut screen = Screen::new(20, 4);
    screen.feed("one\ttwo\r\n日本 語\r\n\r\n".as_bytes());
    assert_eq!(rows(&mut screen), ["onetwo", "日本語"]);
    assert_eq!(screen.cursor(), 3);
}

#[test]
fn the_tail_is_the_screen_up_to_the_cursor() {
    let mut screen = Screen::new(20, 3);
    for line in 0..200 {
        screen.feed(format!("row {line}\r\n").as_bytes());
    }
    let tail = screen.tail();
    assert_eq!((tail.screen, tail.text.rows()), (0, 3));
    assert_eq!((tail.text.last_row(), tail.below), (1, 1));
}

#[test]
fn a_synchronized_update_is_seen_as_it_arrives() {
    let mut screen = Screen::new(20, 3);
    screen.feed(b"\x1b[?2026hhalf");
    assert_eq!(rows(&mut screen), ["half"]);
    screen.feed(b"\x1b[?1049h");
    assert!(screen.is_full_screen());
}

#[test]
fn a_size_no_screen_has_is_cut() {
    let mut screen = Screen::new(u16::MAX, u16::MAX);
    assert_eq!(screen.rows().len(), usize::from(MAX_SIDE));
    let mut screen = Screen::new(0, 0);
    screen.feed("日本\n語".as_bytes());
    screen.resize(1, 1);
}

#[test]
fn screens_of_one_size_are_compared_row_by_row() {
    let rows = |rows: [&str; 3]| rows.map(str::to_owned);
    let ours = rows(["one", "two", ""]);
    assert_eq!(compare(&ours, &ours), (3, 0));
    assert_eq!(compare(&ours, &rows(["", "one", "two"])), (3, 3));
    assert_eq!(compare(&ours, &rows(["one", "2", ""])), (3, 1));
}

#[test]
fn a_screen_is_found_in_the_text_the_core_reads_out() {
    let mut screen = Screen::new(10, 5);
    screen.feed(b"0123456789abc\r\nmiddle\r\nend");
    let ours = screen.rows();
    assert_eq!(
        compare_text(&ours, "0123456789abc\nmiddle\nend\n\n"),
        (5, 0)
    );
    assert_eq!(
        compare_text(&ours, "above\n0123456789abc\nmid dle\nend"),
        (5, 0)
    );
    assert_eq!(compare_text(&ours, "0123456789abc\nmuddle\nend"), (5, 1));
    assert_eq!(compare_text(&ours, "0123456789abc\nmiddle"), (5, 4));
    assert_eq!(compare_text(&ours, "").1, 4);
    let blank = Screen::new(10, 5).rows();
    assert_eq!(compare_text(&blank, "\n"), (5, 0));
    assert_eq!(compare_text(&blank, "something"), (5, 1));
}

#[test]
fn what_a_command_carries_is_not_kept() {
    let mut screen = Screen::new(20, 3);
    screen.feed(b"a\x1b]0;never ending");
    for _ in 0..1000 {
        screen.feed(&[b'q'; 1000]);
    }
    assert!(screen.waiting.len() < 100, "{}", screen.waiting.len());
    // Each of the ways to end one, however the bytes are cut.
    let bytes = b"\x07b\x1b]8;;x\x1b\\c\x1b]0;x\x18d\x1b]\x1b[1me\x1b\x00]0;x\x07f";
    for byte in bytes {
        screen.feed(&[*byte]);
    }
    assert_eq!(rows(&mut screen), ["abcdef"]);
}

#[test]
fn marks_without_end_are_cut() {
    let marks = "\u{301}".repeat(AT_ONCE);
    let mut screen = Screen::new(20, 3);
    screen.feed("a\u{300}".as_bytes());
    for _ in 0..4 {
        screen.feed(marks.as_bytes());
    }
    assert_eq!(screen.rows()[0].chars().count(), 1 + MARKS);
    // A few are shown as they are, also on a wide character.
    let mut screen = Screen::new(20, 3);
    screen.feed("e\u{301}\u{302}\u{65e5}\u{3099}".as_bytes());
    assert_eq!(rows(&mut screen), ["e\u{301}\u{302}\u{65e5}\u{3099}"]);
}

#[test]
fn a_resize_explains_other_rows_but_no_other_text() {
    let line = |n: u32| format!("line{n:03}ofthisscreen");
    let some = |range: std::ops::Range<u32>| range.map(line).collect::<Vec<_>>();
    assert!(is_reflowed(&some(0..10), &some(3..10)));
    assert!(is_reflowed(&some(3..10), &some(0..10)));
    assert!(is_reflowed(&some(0..10), &[some(0..10).concat()]));
    assert!(
        !is_reflowed(&some(0..10), &some(0..9)),
        "the end is missing"
    );
    assert!(!is_reflowed(&some(0..10), &some(8..10)), "too little");
    assert!(!is_reflowed(&some(0..10), &[""; 3]));
}
