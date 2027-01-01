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

/// The gestures that a page offers to do again.
fn offered(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |this, _| {
        let failures = match &this.device_check.card {
            Some(Card::Start(start)) => start.unfinished.as_ref().map(|rest| &rest.failures),
            Some(Card::Summary(summary)) => Some(&summary.failures),
            other => panic!("no page: {other:?}"),
        };
        let all = failures.into_iter().flat_map(|failures| failures.every());
        all.map(|one| one.gesture.clone()).collect()
    })
}

/// A reason is two taps away, and the keyboard that was not at hand turns up. What
/// was skipped can be done later like what failed.
#[gpui::test]
fn what_was_skipped_can_still_be_done(cx: &mut TestAppContext) {
    let bench = Bench::new("back-skipped");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    press(&view, cx, Press::Cannot("必要な機器が手元にない"));
    press(&view, cx, Press::Nothing);
    press(&view, cx, Press::Keep);
    assert_eq!(gesture(&view, cx).0, "c");
    press(&view, cx, Press::Pause);
    rest(&view, cx);
    assert_eq!(offered(&view, cx), ["a", "b"]);
    press(&view, cx, Press::Redo("a".into()));
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    types(&view, cx, "a");
    assert_eq!(gesture(&view, cx), ("c".into(), 1));
    types(&view, cx, "c");
    summary_of(&view, cx);
    // `c` was the last one, see below.
    assert_eq!(offered(&view, cx), ["b", "c"]);
    files_written(&view, cx);
    assert_eq!(
        statuses(&bench.results()),
        [
            pair("i/a", "pass"),
            pair("i/b", "not_observed"),
            pair("i/c", "pass")
        ]
    );
}

/// A finger that slipped onto the right answer passes the gesture, and it closes by
/// itself. The owner who notices says so with another attempt.
#[gpui::test]
fn an_answer_by_mistake_can_be_taken_back(cx: &mut TestAppContext) {
    let bench = Bench::new("back-slip");
    let mut plain = moments();
    for gesture in plain.gestures.iter_mut().take(1) {
        gesture.questions.remove(0);
        gesture.claims.remove(0);
    }
    let (view, cx) = bench.launch(plain, cx);
    first_turn(&view, cx);
    received("x");
    press(&view, cx, answer("plain", "yes"));
    poll_ahead(&view, cx, QUIET);
    assert_eq!(gesture(&view, cx).0, "a", "it closed by itself");
    press(&view, cx, Press::Pause);
    rest(&view, cx);
    assert_eq!(offered(&view, cx), ["moment"]);
    press(&view, cx, Press::Redo("moment".into()));
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    received("x");
    press(&view, cx, answer("plain", "no"));
    press(&view, cx, Press::Keep);
    files_written(&view, cx);
    assert_eq!(statuses(&bench.results()), [pair("i/plain", "fail")]);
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

/// Hosts and settings come back, and the page says so. What the owner had copied
/// does not.
#[gpui::test]
fn the_start_page_says_what_does_not_come_back(cx: &mut TestAppContext) {
    let bench = Bench::new("back-copied");
    let mut copying = words();
    let (view, cx) = bench.launch(copying.clone(), cx);
    let about = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| match &this.device_check.card {
            Some(Card::Start(start)) => start.about.clone(),
            other => panic!("no start page: {other:?}"),
        })
    };
    assert!(!about(&view, cx).contains("クリップボード"));
    copying.gestures[1]
        .prepare
        .push(yebisu_check::catalog::Act::CopyText { text: "x".into() });
    let root = bench.root.join("sessions");
    view.update(cx, |this, cx| {
        this.start_device_check_in(root, Some(copying), Some(hosts), cx);
    });
    wait(&view, cx, "the start page", |this| {
        matches!(this.device_check.card, Some(Card::Start(_)))
    });
    assert!(about(&view, cx).contains("クリップボード"));
}
