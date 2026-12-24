use super::*;
use sheprd_backend::Size;
use sheprd_terminal::Emulator;

fn matches(cols: u16, text: &str, query: &str) -> Vec<(u32, u16, u32, u16)> {
    let size = Size::new(cols, 6).unwrap_or_else(|e| panic!("{e}"));
    let mut emulator = Emulator::new(size, 100);
    emulator.feed(text.as_bytes());
    let frame = emulator.frame();
    let mut matcher = Matcher::new(query);
    for (row, cells) in (0..).zip(frame.cells.chunks(usize::from(cols))) {
        matcher.row(row, cells);
    }
    let found = matcher.finish().into_iter();
    found
        .map(|m| (m.start.row, m.start.col, m.end.row, m.end.col))
        .collect()
}

#[test]
fn issue_89_a_match_is_found_across_a_wrapped_row_but_not_two_lines() {
    assert_eq!(matches(8, "abcdefneedle", "needle"), [(0, 6, 1, 3)]);
    assert_eq!(matches(8, "abcdefne\r\nedle", "needle"), []);
}

#[test]
fn issue_89_wide_glyphs_are_whole_letters() {
    assert_eq!(matches(12, "a日本語b", "本"), [(0, 3, 0, 4)]);
    assert_eq!(matches(12, "a日本語b", "語b"), [(0, 5, 0, 7)]);
    // "日" does not fit the last cell and starts the next row.
    assert_eq!(matches(5, "ab本日", "日"), [(1, 0, 1, 1)]);
}

#[test]
fn issue_89_a_capital_in_the_query_makes_case_count() {
    assert_eq!(matches(20, "Error error", "error").len(), 2);
    assert_eq!(matches(20, "Error error", "Error"), [(0, 0, 0, 4)]);
    assert_eq!(matches(20, "text", ""), []);
}

#[test]
fn issue_89_steps_go_past_the_current_match_and_round_the_ends() {
    use SearchDirection::{Backward, Forward};
    let at = |row| TextRange {
        start: TextPoint { row, col: 2 },
        end: TextPoint { row, col: 4 },
    };
    let found = [at(5), at(100), at(199)];
    let cursor = |row| TextPoint { row, col: 0 };
    let step = |direction, previous| choose(&found, direction, previous, cursor(150));
    assert_eq!(step(Backward, None), Some(1));
    assert_eq!(step(Forward, None), Some(2));
    assert_eq!(step(Backward, Some(at(100))), Some(0));
    assert_eq!(step(Backward, Some(at(5))), Some(2));
    assert_eq!(step(Forward, Some(at(199))), Some(0));
    assert_eq!(choose(&[], Forward, None, cursor(0)), None);
}
