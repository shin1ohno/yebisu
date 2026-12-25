use super::*;
use crate::{session::Session, test_support::Tape};

/// The caret and row after each key, where they are known.
fn lines(session: &Session) -> Vec<Option<(u16, String)>> {
    let timeline = &session.timeline;
    let after = timeline.state(timeline.states.len() - 1);
    derive(timeline, timeline.state(1), after, &session.keys)
        .iter()
        .map(|state| {
            let (row, caret) = state.as_ref()?.line()?;
            Some((caret.x, crate::shown::line_text(timeline, &row.cells)))
        })
        .collect()
}

fn known(x: u16, line: &str) -> Option<(u16, String)> {
    Some((x, line.to_owned()))
}

#[test]
fn the_last_screen_without_what_came_later() {
    let session = Tape::new()
        .out(1, "$ ")
        .key(10, "a")
        .key(11, "日本")
        .key(12, "x")
        .out(20, "a日本x")
        .session();
    assert_eq!(
        lines(&session),
        [known(3, "$ a"), known(7, "$ a日本"), None]
    );
}

#[test]
fn a_key_nobody_can_know_is_fine_when_only_text_follows() {
    let session = Tape::new()
        .out(1, "$ ")
        .named(10, "up")
        .key(11, "x")
        .out(20, "lsx")
        .session();
    assert_eq!(lines(&session), [known(4, "$ ls"), None]);
}

#[test]
fn nothing_is_derived_past_a_key_that_is_not_text() {
    let session = Tape::new()
        .out(1, "$ ")
        .key(10, "a")
        .named(11, "enter")
        .out(20, "a\r\n$ ")
        .session();
    assert_eq!(lines(&session), [None, None]);
}

#[test]
fn nothing_is_derived_when_the_text_is_not_right_before_the_caret() {
    for shown in ["ba", "ab ", "abz\u{8}", "**"] {
        let session = Tape::new()
            .out(1, "$ ")
            .key(10, "a")
            .key(11, "b")
            .out(20, shown)
            .session();
        assert_eq!(lines(&session), [None, None], "{shown:?}");
    }
}

#[test]
fn a_suggestion_after_the_caret_is_no_text() {
    let session = Tape::new()
        .out(1, "$ ")
        .key(10, "a")
        .key(11, "b")
        .out(20, "ab\u{1b}7\u{1b}[2mcde\u{1b}[0m\u{1b}8")
        .session();
    assert_eq!(lines(&session), [known(3, "$ a"), None]);
}

#[test]
fn nothing_is_derived_when_a_word_wrapped() {
    let burst = |before: &str, first: &str, after: &str| {
        let tape = Tape::new().out(1, before);
        let tape = if first == "up" {
            tape.named(10, first)
        } else {
            tape.key(10, first)
        };
        lines(&tape.key(11, "h").key(12, "t").out(20, after).session())
    };
    // "fi" stood on the first row; the last screen has it on the second.
    let moved = "\r\u{1b}[16C\u{1b}[K\r\nfight";
    assert_eq!(burst("the quick brown fi", "g", moved), [None, None, None]);
    // Nothing but blanks was left of the caret, so only the width can tell.
    assert_eq!(burst("  ", "a ", "a\r\n  ht"), [None, None, None]);
    // A key without a width: the row above is another one.
    let recalled = "a line\r\n$ ht";
    assert_eq!(burst("old\r\n$ ", "up", recalled), [None, None, None]);
}
