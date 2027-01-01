//! The ways back of an owner who stopped, or whose finger slipped: each leads to
//! the gesture once, and the page says where the session stands.
use super::{hour_tests::*, relaunch_tests::quit, tests::*, *};
use crate::device_check::{bench_tests::*, view_model::Turn};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;
use yebisu_check::session::Unsettled;

/// The failed gesture that the card shows is on the page of the pause as well.
#[gpui::test]
fn the_gesture_that_failed_just_now_is_done_again_once(cx: &mut TestAppContext) {
    let bench = Bench::new("back-running");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    for text in ["a", "b"] {
        types(&view, cx, text);
    }
    received("x");
    poll_ahead(&view, cx, Duration::ZERO);
    press(&view, cx, Press::Pause);
    assert_eq!(rest(&view, cx).failures.all[0].gesture, "c");
    press(&view, cx, Press::Redo("c".into()));
    assert_eq!(gesture(&view, cx), ("c".into(), 2));
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    types(&view, cx, "c");
    let summary = summary_of(&view, cx);
    assert_eq!((summary.passed, summary.failed), (3, 0));
    files_written(&view, cx);
    assert_eq!(whys(&bench.results()).len(), 4, "c twice");
}

/// A pause while an early gesture is done again: the hour stands where it was.
#[gpui::test]
fn the_page_counts_from_where_the_session_stands(cx: &mut TestAppContext) {
    let bench = Bench::new("back-count");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    types(&view, cx, "x");
    types(&view, cx, "b");
    press(&view, cx, Press::Pause);
    let before = rest(&view, cx);
    press(&view, cx, Press::Redo("a".into()));
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    press(&view, cx, Press::Pause);
    let after = rest(&view, cx);
    assert_eq!((before.done, before.ahead), (2, 1));
    assert_eq!((after.done, after.ahead), (2, 1), "{}", after.line);
    assert!(after.line.contains("2個まで済み"), "{}", after.line);
}

/// The hour was over, and one gesture of it was being done again. With a new build
/// that one is left to do, not everything after it once more.
#[gpui::test]
fn a_new_build_goes_on_with_the_one_gesture_that_was_left(cx: &mut TestAppContext) {
    let bench = Bench::new("back-build");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(words(), cx);
        first_turn(&view, cx);
        for text in ["x", "b", "c"] {
            types(&view, cx, text);
        }
        summary_of(&view, cx);
        press(&view, cx, Press::Redo("a".into()));
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
    }
    of_another_build(&bench);
    let (view, cx) = bench.launch(words(), &mut second);
    rest(&view, cx);
    press(&view, cx, Press::GoOn);
    assert_eq!(gesture(&view, cx), ("a".into(), 1));
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    types(&view, cx, "a");
    let summary = summary_of(&view, cx);
    assert_eq!((summary.passed, summary.failed), (1, 0));
}

/// The newest session was recorded by another build, in an earlier second.
fn of_another_build(bench: &Bench) {
    let dir = bench.session();
    let mut results = json(&dir.join("results.json"));
    results["build"]["commit"] = "another".into();
    std::fs::write(dir.join("results.json"), results.to_string())
        .unwrap_or_else(|error| panic!("{error}"));
    std::fs::rename(&dir, dir.with_file_name("20200101T000000Z"))
        .unwrap_or_else(|error| panic!("{error}"));
}

/// 「操作したのに反応がない」 with a question still open: the record has it all, so
/// the card must not send the owner back to do it again.
#[gpui::test]
fn only_an_answer_is_missing_when_the_hand_did_it_all(cx: &mut TestAppContext) {
    let bench = Bench::new("back-answer");
    let mut plain = moments();
    for gesture in plain.gestures.iter_mut().take(1) {
        gesture.questions.remove(0);
        gesture.claims.remove(0);
    }
    let (view, cx) = bench.launch(plain, cx);
    first_turn(&view, cx);
    press(&view, cx, Press::Nothing);
    let turn = |view: &Entity<Smoke>, cx: &mut VisualTestContext| step(view, cx).turn;
    assert_eq!(
        turn(&view, cx),
        Turn::Unsettled(Unsettled::Nothing),
        "nobody typed anything"
    );
    received("x");
    press(&view, cx, Press::Nothing);
    assert_eq!(turn(&view, cx), Turn::Unsettled(Unsettled::Unanswered));
    press(&view, cx, answer("plain", "yes"));
    assert_eq!(turn(&view, cx), Turn::Settled);
    poll_ahead(&view, cx, QUIET);
    files_written(&view, cx);
    assert_eq!(statuses(&bench.results()), [pair("i/plain", "pass")]);
}
