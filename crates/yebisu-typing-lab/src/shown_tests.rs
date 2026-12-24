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
    assert_eq!(shown.lines(&session.timeline), ["日日cd"]);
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
    let wrong = shown.wrong(&session.timeline, &[1]);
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
    assert!(shown.wrong(&session.timeline, &[1]).is_empty());
    assert!(shown.equals(&session.timeline, session.timeline.state(1)));
    assert!(shown.stale_suggestion(&session.timeline, session.timeline.state(1)));
}

#[test]
fn a_wrapped_line_is_one_line() {
    let long = "a line that is wider than twenty";
    let session = Tape::new().out(1, &format!("{long}\r\nnext")).session();
    let shown = Shown {
        base: 1,
        ..Shown::default()
    };
    assert_eq!(shown.lines(&session.timeline), [long, "next"]);
}
