//! Answers that reached a wrong or closed question: every rule once, and what
//! must not be mistaken for one.

use super::book::*;
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    record::{EndedBy, Handed},
    report::{Broken, Options, Report, compare},
};

fn found(report: &Report) -> Vec<(Broken, bool)> {
    let found = report.audit.found.iter();
    found.map(|found| (found.broken, found.certain)).collect()
}

/// Question 1, answered on the iPhone with press 5 and taken by the agent.
fn answered() -> Book {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .applied(20_010, 1, 5, PHONE);
    book
}

#[test]
fn a_good_answer_breaks_no_rule() {
    let audit = answered().report().audit;
    assert_eq!((audit.checked, audit.wrong, audit.unproven), (1, 0, 0));
    assert!(audit.found.is_empty() && audit.complete);
}

#[test]
fn late_presses_that_were_refused_are_fine() {
    let mut book = answered();
    book.answer(30_000, 29_900, 1, 6, PHONE, "watch").decide(
        30_010,
        1,
        6,
        PHONE,
        Outcome::Closed(Closed::Answered),
    );
    assert!(book.report().audit.found.is_empty());
}

#[test]
fn an_answer_for_another_question_is_the_worst() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .wait(11_000, 2)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .applied(20_010, 2, 5, PHONE);
    let audit = book.report().audit;
    assert_eq!(audit.found[0].broken, Broken::WrongQuestion);
    assert_eq!(audit.found[0].question, question(2));
    assert_eq!(audit.found[0].request, Some(request(5)));
    assert_eq!(audit.wrong, 1);
}

#[test]
fn one_press_for_two_questions() {
    let mut book = answered();
    book.wait(30_000, 2)
        .answer(31_000, 30_900, 2, 5, PHONE, "phone")
        .commit(31_010, 2, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::PressUsedTwice, true)]);
    // Another device may draw the same number.
    let mut book = answered();
    book.pair(25_000, TABLET, "tablet")
        .wait(30_000, 2)
        .answer(31_000, 30_900, 2, 5, TABLET, "tablet")
        .applied(31_010, 2, 5, TABLET);
    assert!(book.report().audit.found.is_empty());
}

#[test]
fn an_answer_to_a_question_that_was_never_asked() {
    let mut book = Book::hub();
    book.answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::NoWait, true)]);
    // The wait may have been in a hole: then it cannot be excluded.
    let mut book = answered();
    book.lines.remove(2);
    let report = book.report();
    assert_eq!(report.audit.found[0].broken, Broken::NoWait);
    assert!(!report.audit.found[0].certain);
    assert_eq!((report.audit.wrong, report.audit.unproven), (0, 1));
}

#[test]
fn an_answer_after_the_end() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .terminal(15_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::AfterEnd, true)]);
}

#[test]
fn an_answer_in_the_next_run() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .start(15_000, "0.1.1")
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::AfterRestart, true)]);
}

#[test]
fn a_new_run_may_write_down_that_it_does_not_know() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE)
        .start(30_000, "0.1.1")
        .hand(30_001, 1, 5, Handed::Unknown)
        .decide(30_001, 1, 5, PHONE, Outcome::Unknown)
        .end(30_001, 1, EndedBy::AgentGone, Closed::Withdrawn);
    let report = book.report();
    assert!(report.audit.found.is_empty());
    assert_eq!(report.totals.answers.unknown, 1);
    // But not that the agent took it.
    book.lines[6].event = book_hand(Handed::Applied);
    assert_eq!(found(&book.report()), [(Broken::AfterRestart, true)]);
}

fn book_hand(result: Handed) -> yebisu_bell_core::record::Event {
    yebisu_bell_core::record::Event::HandedOver {
        question: question(1),
        request: request(5),
        result,
    }
}

#[test]
fn two_answers_for_one_question() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE)
        .answer(20_020, 19_950, 1, 6, PHONE, "watch")
        .commit(20_030, 1, 6, PHONE)
        .hand(20_040, 1, 6, Handed::Applied)
        .hand(20_050, 1, 5, Handed::Applied);
    let report = book.report();
    assert_eq!(
        found(&report),
        [
            (Broken::SecondAnswer, true),
            (Broken::HandedOtherPress, true),
            (Broken::HandedTwice, true),
        ]
    );
    // Presses 5 and 6, although three lines are wrong.
    assert_eq!((report.audit.wrong, report.audit.checked), (2, 2));
}

#[test]
fn an_answer_after_expiry() {
    let mut book = Book::hub();
    book.lifetime = 60_000;
    book.wait(10_000, 1)
        .answer(70_500, 70_400, 1, 5, PHONE, "phone")
        .applied(70_900, 1, 5, PHONE);
    assert!(
        book.report().audit.found.is_empty(),
        "written a moment later"
    );
    let mut book = Book::hub();
    book.lifetime = 60_000;
    book.wait(10_000, 1)
        .answer(71_500, 71_400, 1, 5, PHONE, "phone")
        .applied(71_501, 1, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::AfterExpiry, true)]);
}

#[test]
fn an_answer_to_a_question_devices_can_only_look_at() {
    let mut book = Book::hub();
    book.answerable = false;
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::NotAnswerable, true)]);
}

#[test]
fn an_answer_of_a_removed_device() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .revoke(15_000, PHONE)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::RevokedDevice, true)]);
}

#[test]
fn an_answer_that_no_device_sent() {
    let mut book = Book::hub();
    book.wait(10_000, 1).applied(20_010, 1, 5, PHONE);
    assert_eq!(found(&book.report()), [(Broken::NeverReceived, true)]);
}

#[test]
fn a_hand_over_without_acceptance() {
    let mut book = Book::hub();
    book.wait(10_000, 1).hand(20_000, 1, 5, Handed::Applied);
    assert_eq!(found(&book.report()), [(Broken::HandedWithoutCommit, true)]);
    let mut book = Book::hub();
    book.hand(20_000, 1, 5, Handed::Applied);
    assert_eq!(found(&book.report()), [(Broken::HandedWithoutCommit, true)]);
}

#[test]
fn applied_without_acceptance() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .decide(20_010, 1, 5, PHONE, Outcome::Applied);
    assert_eq!(
        found(&book.report()),
        [(Broken::AppliedWithoutCommit, true)]
    );
    // `unknown` is what the hub says when it lost the host in between.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .decide(20_010, 1, 5, PHONE, Outcome::Unknown);
    assert!(book.report().audit.found.is_empty());
}

#[test]
fn a_question_asked_twice() {
    let mut book = Book::hub();
    book.wait(10_000, 1).terminal(11_000, 1).wait(12_000, 1);
    let report = book.report();
    assert_eq!(found(&report), [(Broken::QuestionReused, true)]);
    assert_eq!(report.questions, 1);
}

#[test]
fn a_test_question_is_audited_like_any_other() {
    let mut book = Book::hub();
    book.source = "ask_test";
    book.wait(10_000, 1)
        .terminal(15_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    let report = book.report();
    assert_eq!((report.questions, report.audit.wrong), (0, 1));
}

#[test]
fn the_range_applies_to_the_answer() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .terminal(15_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    let since = |since: u64| {
        let options = Options {
            since_ms: Some(T0 + since),
            ..Options::default()
        };
        let audit = compare(&[book.as_hub()], &options).audit;
        (audit.checked, audit.wrong)
    };
    assert_eq!(since(20_010), (1, 1));
    assert_eq!(since(20_011), (0, 0));
}

#[test]
fn a_satellites_answers_are_audited_in_its_own_record() {
    let mut there = Book::satellite();
    there
        .wait(10_000, 1)
        .terminal(15_000, 1)
        .answer(20_050, 19_900, 1, 5, PHONE, "phone")
        .commit(20_060, 1, 5, PHONE);
    let mut hub = Book::hub();
    hub.answer(20_000, 19_900, 1, 5, PHONE, "phone");
    let report = compare(&[hub.as_hub(), there.as_satellite()], &Options::default());
    assert_eq!(found(&report), [(Broken::AfterEnd, true)]);
    assert_eq!(report.audit.found[0].record, "mini");
}
