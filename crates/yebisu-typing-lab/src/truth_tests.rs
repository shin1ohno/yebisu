use super::*;
use crate::test_support::{Tape, typed};

fn text(session: &Session, state: usize) -> String {
    session.timeline.text_at(state, 0)
}

fn truths(tape: &Tape) -> (Session, Vec<Truth>) {
    let session = tape.session();
    let truths = Truths::new(&session);
    (session, truths.keys)
}

#[test]
fn each_slow_key_has_its_own_truth() {
    let (session, truths) = truths(&typed("abc"));
    let shown: Vec<String> = truths
        .iter()
        .map(|truth| text(&session, truth.state))
        .collect();
    assert_eq!(shown, ["$ a", "$ ab", "$ abc"]);
    assert!(
        truths
            .iter()
            .all(|truth| truth.changed && !truth.is_group())
    );
}

#[test]
fn keys_faster_than_the_redraw_share_the_last_truth() {
    // Too few keys to measure the redraw: 50 ms are assumed.
    let tape = Tape::new()
        .out(0, "$ ")
        .key(1000, "a")
        .key(1020, "b")
        .out(1030, "a")
        .out(1041, "b")
        .key(1500, "c")
        .out(1502, "c");
    let (session, truths) = truths(&tape);
    assert_eq!(
        truths
            .iter()
            .map(|truth| (truth.first, truth.last))
            .collect::<Vec<_>>(),
        [(0, 1), (0, 1), (2, 2)]
    );
    assert_eq!(text(&session, truths[0].state), "$ ab");
    assert_eq!(session.timeline.state(truths[0].settled).t, 1_041_000);
}

#[test]
fn a_late_answer_is_not_taken_for_the_next_key() {
    // "a" is answered after "b" was typed, long after the redraw time.
    let tape = Tape::new()
        .out(0, "$ ")
        .key(1000, "a")
        .key(1100, "b")
        .out(1110, "a")
        .out(1112, "b");
    let (session, truths) = truths(&tape);
    assert_eq!((truths[0].first, truths[0].last), (0, 1));
    assert_eq!(text(&session, truths[0].state), "$ ab");
}

#[test]
fn a_commit_drawn_piece_by_piece_is_judged_whole() {
    let tape = Tape::new()
        .out(0, "$ ")
        .key(1000, "日本語")
        .out(1004, "日")
        .out(1005, "本")
        .out(1006, "語");
    let (session, truths) = truths(&tape);
    assert_eq!(text(&session, truths[0].state), "$ 日本語");
    assert_eq!(session.timeline.state(truths[0].settled).t, 1_006_000);
}

#[test]
fn a_key_without_an_effect_changes_nothing() {
    let tape = Tape::new()
        .out(0, "$ ")
        .named(1000, "left")
        .key(2000, "a")
        .out(2002, "a");
    let (_, truths) = truths(&tape);
    assert_eq!(
        truths.iter().map(|truth| truth.changed).collect::<Vec<_>>(),
        [false, true]
    );
}

#[test]
fn what_happens_much_later_is_not_the_key() {
    let tape = typed("a").out(4000, "\r\nnews\r\n$ ");
    let (session, truths) = truths(&tape);
    assert_eq!(text(&session, truths[0].state), "$ a");
}
