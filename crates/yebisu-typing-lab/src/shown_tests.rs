use super::*;
use crate::test_support::Tape;
use yebisu_predict::OverlayCell;

fn cell(x: u16, y: u16, symbol: &str, width: u8) -> OverlayCell {
    OverlayCell {
        x,
        y,
        symbol: symbol.to_owned(),
        style: Style::default(),
        width,
        unconfirmed: true,
    }
}

#[test]
fn a_wide_guess_takes_two_columns() {
    let session = Tape::new().out(1, "ab日cd").session();
    let mut shown = Shown::default();
    let overlay = Overlay {
        cells: vec![cell(0, 0, "日", 2)],
        caret: None,
    };
    shown.set(1, Some(&overlay), &session.timeline);
    assert_eq!(shown.text(&session.timeline), ["日日cd"]);
}

#[test]
fn a_symbol_no_screen_had_is_wrong_everywhere() {
    let session = Tape::new().out(1, "ab").session();
    let mut shown = Shown::default();
    let overlay = Overlay {
        cells: vec![cell(1, 0, "z", 1), cell(5, 0, " ", 1)],
        caret: Some((2, 0)),
    };
    shown.set(1, Some(&overlay), &session.timeline);
    let wrong = shown.wrong(&session.timeline, [session.timeline.state(1)]);
    assert_eq!(wrong.len(), 1, "a blank over a blank is right: {wrong:?}");
    assert_eq!(wrong[0].want, session.timeline.symbols.look("b"));
}

#[test]
fn erasing_a_suggestion_is_right() {
    let session = Tape::new()
        .out(1, "$ g\u{1b}7\u{1b}[2mit status\u{1b}[0m\u{1b}8")
        .session();
    let mut shown = Shown::default();
    let overlay = Overlay {
        cells: vec![cell(3, 0, " ", 1), cell(4, 0, " ", 1)],
        caret: Some((3, 0)),
    };
    shown.set(1, Some(&overlay), &session.timeline);
    assert!(
        shown
            .wrong(&session.timeline, [session.timeline.state(1)])
            .is_empty()
    );
    assert!(shown.equals(&session.timeline, session.timeline.state(1)));
    assert!(shown.stale_suggestion(&session.timeline, session.timeline.state(1)));
}

#[test]
fn the_servers_lines_are_compared_as_rows() {
    let strings = |rows: &[&str]| rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>();
    // The server joins wrapped rows and then shows older lines above them.
    let server = wrapped(&strings(&["old", "abcdefgh日本", "end", ""]), 9);
    assert_eq!(server, ["old", "abcdefgh", "日本", "end"]);
    let shown = strings(&["abcdefgh", "日本", "end"]);
    let same = |rows: Vec<(String, String)>| rows.iter().all(|(a, b)| a == b);
    assert!(same(beside_server(&shown, &server)));
    assert!(!same(beside_server(&shown, &server[..3])));
    assert!(!same(beside_server(&strings(&["new", "end"]), &server)));
}

#[test]
fn a_resized_terminal_has_screens_of_both_sizes() {
    let mut tape = Tape::new().out(1, "$ hello world again");
    tape.0.entries.push(crate::recording::Entry::Size {
        t: 5_000,
        cols: 10,
        rows: 3,
    });
    let session = tape.session();
    let sizes: Vec<_> = (1..session.timeline.states.len())
        .map(|state| yebisu_predict::Screen::size(&session.timeline.view(state)))
        .collect();
    assert_eq!(sizes, [(20, 6), (10, 3)]);
    let shown = Shown {
        base: 2,
        ..Shown::default()
    };
    let text = shown.text(&session.timeline).concat();
    assert!(text.ends_with("rld again"), "{text}");
}

#[test]
fn a_line_that_wraps_into_an_empty_row_is_one_line() {
    // Twenty characters and a space: the cursor is on an empty second row.
    let session = Tape::new()
        .out(1, "old\r\n12345678901234567890 \r\nend")
        .session();
    let shown = Shown {
        base: 1,
        ..Shown::default()
    };
    assert_eq!(shown.text(&session.timeline).len(), 4);
    assert_eq!(
        shown.joined(&session.timeline),
        ["old", "12345678901234567890", "end"]
    );
}

#[test]
fn a_variation_selector_is_no_difference() {
    let strings = |rows: &[&str]| rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>();
    let rows = beside_server(
        &strings(&["one \u{fe0e}two", "\u{2764}\u{fe0f} x"]),
        &strings(&["one two", "\u{2764} y"]),
    );
    assert_eq!(rows[0].0, rows[0].1);
    assert_ne!(rows[1].0, rows[1].1, "a letter still is one");
}
