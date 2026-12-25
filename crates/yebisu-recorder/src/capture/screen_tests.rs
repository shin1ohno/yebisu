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
