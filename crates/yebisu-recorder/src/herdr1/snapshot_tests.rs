use super::*;
use crate::herdr1::row::parse;

fn view(above: u64, rows: u16) -> View {
    View {
        above,
        rows,
        scrolled: false,
    }
}

fn join(text: &str, from: u64, view: View, cols: u16, screen: &str) -> Option<(Snapshot, Fit)> {
    Snapshot::join(Parts {
        text,
        from,
        whole: from == 0,
        starts_line: true,
        view,
        cols,
        screen: parse(screen, view.rows.into()),
    })
}

#[test]
fn text_and_screen_of_one_moment_fit() {
    let (snapshot, fit) = join("old\nolder\none\ntwo", 0, view(2, 4), 20, "one\r\ntwo")
        .unwrap_or_else(|| panic!("a fit"));
    assert_eq!(fit, Fit::Exact);
    assert_eq!((snapshot.above, snapshot.open), (2, 0));
    assert_eq!(snapshot.screen.len(), 4);
}

#[test]
fn different_moments_do_not_fit() {
    // The screen scrolled on, was redrawn, or was cleared in between.
    assert_eq!(join("a\none\ntwo", 0, view(1, 2), 20, "two\r\nthree"), None);
    assert_eq!(join("a\none\n3s", 0, view(1, 2), 20, "one\r\n4s"), None);
    assert_eq!(join("a\none\ntwo", 0, view(1, 2), 20, ""), None);
    assert_eq!(join("two", 0, view(0, 2), 20, "one\r\ntwo"), None);
}

#[test]
fn rows_of_a_wrapped_line_are_marked() {
    let (snapshot, fit) = join(
        "0123456789abcde\nx",
        0,
        view(0, 4),
        10,
        "0123456789\r\nabcde\r\nx",
    )
    .unwrap_or_else(|| panic!("a fit"));
    assert_eq!(fit, Fit::Exact);
    let wraps: Vec<bool> = snapshot.screen.iter().map(|row| row.wrapped).collect();
    assert_eq!(wraps, [true, false, false, false]);
}

#[test]
fn a_line_that_starts_above_the_screen_is_split_at_the_row() {
    let line = "0123456789abcde fghijklmn";
    let (snapshot, fit) =
        join(line, 0, view(1, 2), 10, "abcde fghi\r\njklmn").unwrap_or_else(|| panic!("a fit"));
    assert_eq!(fit, Fit::Exact);
    assert_eq!((snapshot.above, snapshot.open), (0, 10));
}

#[test]
fn a_blank_screen_still_counts_the_blank_rows_above_it() {
    let (snapshot, fit) = join("one", 0, view(3, 4), 20, "").unwrap_or_else(|| panic!("a fit"));
    assert_eq!(fit, Fit::Exact);
    assert_eq!(snapshot.lines, ["one", "", ""]);
    assert_eq!(snapshot.above, 3);
}

#[test]
fn another_count_of_rows_is_a_loose_fit() {
    // A row scrolled after the height was asked for, or a wider character.
    let (_, fit) = join("a\nb\none", 0, view(1, 2), 20, "one").unwrap_or_else(|| panic!("a fit"));
    assert_eq!(fit, Fit::Loose);
}

#[test]
fn text_alone_is_a_moment_too_and_keeps_the_colours_it_can() {
    let text = "h0\nh1\n0123456789abc\nred\nnew";
    let parts = Parts {
        text,
        from: 5,
        whole: false,
        starts_line: true,
        // The long line's first row is the last one above the screen.
        view: view(8, 4),
        cols: 10,
        screen: parse("\x1b[32mgreen\x1b[0m\r\nnew", 4),
    };
    let snapshot = Snapshot::of_text(parts, &parse("\x1b[31mred", 4), 9);
    assert_eq!((snapshot.base, snapshot.above, snapshot.open), (8, 2, 10));
    let rows: Vec<String> = snapshot.screen.iter().map(Row::text).collect();
    assert_eq!(rows, ["abc", "red", "new", ""]);
    assert_eq!(snapshot.screen[1].spans[0].style, "\x1b[31m");
    // Blank rows at the end of the history are not in the text.
    let parts = Parts {
        text: "h0",
        from: 0,
        whole: true,
        starts_line: true,
        view: view(4, 2),
        cols: 10,
        screen: Vec::new(),
    };
    let snapshot = Snapshot::of_text(parts, &[], 4);
    assert_eq!((snapshot.above, snapshot.lines.len()), (4, 4));
    assert_eq!(snapshot.screen, vec![Row::default(); 2]);
}

#[test]
fn a_scrolled_window_shows_where_the_screen_starts() {
    let frame = parse("h1\r\nh2\r\ntop\r\nlonger row\r\nend", 5);
    assert_eq!(rows_of("top\nlonger rowend", &frame), Some(3));
    assert_eq!(rows_of("", &parse("h1\r\nh2", 5)), Some(0));
    assert_eq!(rows_of("top\nother", &frame), None);
}
