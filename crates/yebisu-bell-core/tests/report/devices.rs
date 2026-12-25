//! Which questions and which devices get a row.

use super::book::*;
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    record::{Event, Handed, PushPurpose},
    report::{Class, Options, Reason, Report, TEST_SOURCE, What, compare},
};

fn devices(report: &Report, number: u16) -> Vec<yebisu_bell_core::id::DeviceId> {
    let rows = report.rows.iter();
    rows.filter(|row| row.question == question(number))
        .map(|row| row.device)
        .collect()
}

#[test]
fn every_device_paired_at_that_time_gets_a_row() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .pair(20_000, TABLET, "tablet")
        .wait(30_000, 2)
        .revoke(60_000, PHONE)
        .wait(70_000, 3)
        .revoke(80_000, TABLET)
        .wait(90_000, 4);
    let report = book.report();
    assert_eq!(devices(&report, 1), [PHONE]);
    assert_eq!(devices(&report, 2), [PHONE, TABLET]);
    assert_eq!(devices(&report, 3), [TABLET]);
    assert!(devices(&report, 4).is_empty());
    assert_eq!((report.questions, report.without_device), (4, 1));
}

#[test]
fn a_device_removed_before_the_notice_was_due_needed_none() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .ask(10_200, 1, 1, PHONE)
        .revoke(15_000, PHONE);
    let row = book.row(1);
    assert_eq!(row.class, Class::NotNeeded);
    assert_eq!(row.reason, Some(Reason::DeviceRevoked));
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .ask(10_200, 1, 1, PHONE)
        .revoke(30_000, PHONE);
    let row = book.row(1);
    assert_eq!((row.class, row.settled), (Class::Never, true));
}

#[test]
fn a_device_can_be_paired_again() {
    let mut book = Book::hub();
    book.revoke(5_000, PHONE)
        .wait(10_000, 1)
        .pair(20_000, PHONE, "phone")
        .wait(30_000, 2);
    let report = book.report();
    assert!(devices(&report, 1).is_empty());
    assert_eq!(devices(&report, 2), [PHONE]);
}

#[test]
fn a_watch_that_mirrors_its_iphone_has_no_rows() {
    let mut book = Book::hub();
    book.pair(2, WATCH, "watch")
        .wait(10_000, 1)
        .ask(10_200, 1, 1, PHONE)
        .received(11_000, 1, 1, PHONE);
    let report = book.report();
    assert_eq!(devices(&report, 1), [PHONE]);
    assert_eq!(report.totals.notices.mirroring, 1);
    // One that the hub pushes to is a device like the others.
    book.wait(20_000, 2)
        .ask(20_100, 2, 2, PHONE)
        .ask(20_100, 3, 2, WATCH);
    let report = book.report();
    assert_eq!(devices(&report, 1), [PHONE, WATCH]);
    assert_eq!(row(&report, 1, WATCH).unwrap().class, Class::Never);
    assert_eq!(report.totals.notices.mirroring, 0);
}

#[test]
fn a_device_without_a_pairing_line_is_not_forgotten() {
    // The record is whole but starts with a device already known.
    let mut book = Book::bare(HUB);
    book.start(0, "0.1.1")
        .wait(10_000, 1)
        .wait(20_000, 2)
        .ask(20_100, 1, 2, PHONE);
    let report = book.report();
    assert_eq!(devices(&report, 1), [PHONE]);
    let row = row(&report, 1, PHONE).unwrap();
    assert_eq!(row.device_kind, "unknown");
    let faults: Vec<_> = report.faults.iter().map(|fault| fault.what).collect();
    assert_eq!(faults, [What::NoPairing]);
    // Its pairing line is in a hole: it counts from the hole on.
    let mut lost = Book::bare(HUB);
    lost.start(0, "0.1.1")
        .wait(10_000, 1)
        .pair(15_000, PHONE, "phone")
        .wait(20_000, 2)
        .ask(20_100, 1, 2, PHONE);
    lost.lines.remove(2);
    let report = lost.report();
    assert!(devices(&report, 1).is_empty());
    assert_eq!(devices(&report, 2), [PHONE]);
}

#[test]
fn questions_made_for_a_test_are_counted_apart() {
    let mut book = Book::hub();
    book.wait(10_000, 1);
    book.source = TEST_SOURCE;
    book.wait(20_000, 2);
    book.source = "claude_hook";
    book.agent = "ask-test";
    book.wait(30_000, 3);
    book.agent = "claude";
    book.start(40_000, "0.1.1+trial").wait(50_000, 4);
    book.start(60_000, "0.1.1").wait(70_000, 5);
    let report = book.report();
    assert_eq!(report.questions, 2);
    assert_eq!((report.excluded.test, report.excluded.trial), (2, 1));
    assert!(devices(&report, 2).is_empty() && devices(&report, 4).is_empty());
    assert_eq!(report.records[0].trials, 1);
    let everything = Options {
        include_tests: true,
        ..Options::default()
    };
    let report = compare(&[book.as_hub()], &everything);
    assert_eq!((report.questions, report.excluded.trial), (5, 0));
    assert!(report.includes_tests);
}

#[test]
fn a_question_that_devices_can_only_look_at_is_a_real_question() {
    let mut book = Book::hub();
    book.answerable = false;
    book.wait(10_000, 1);
    let row = book.row(1);
    assert!(!row.answerable);
    assert_eq!(row.class, Class::Never);
}

#[test]
fn the_range_selects_questions_and_keeps_the_evidence() {
    let mut book = Book::hub();
    book.wait(10_000, 1).wait(20_000, 2).wait(30_000, 3);
    // The receipt lies outside the range of its question.
    book.ask(30_100, 1, 3, PHONE).received(30_900, 1, 3, PHONE);
    let options = Options {
        since_ms: Some(T0 + 20_000),
        until_ms: Some(T0 + 30_001),
        ..Options::default()
    };
    let report = compare(&[book.as_hub()], &options);
    assert_eq!(report.questions, 2);
    assert!(devices(&report, 1).is_empty());
    assert_eq!(row(&report, 3, PHONE).unwrap().class, Class::Arrived);
}

#[test]
fn a_question_nobody_wrote_down_is_reported() {
    let mut book = Book::hub();
    book.ask(10_000, 1, 1, PHONE)
        .sent(11_000, PushPurpose::Gone, 2, 2, PHONE);
    let report = book.report();
    assert!(report.rows.is_empty());
    let fault = &report.faults[0];
    assert_eq!((fault.what, fault.amount), (What::NoWait, 1));
    // Any line that only a real question can have is enough.
    let named = |write: fn(&mut Book)| {
        let mut book = Book::hub();
        write(&mut book);
        let faults = book.report().faults;
        faults.iter().any(|fault| fault.what == What::NoWait)
    };
    assert!(named(|book| {
        book.received(10_000, 1, 1, PHONE);
    }));
    assert!(named(|book| {
        book.terminal(10_000, 1);
    }));
    assert!(named(|book| {
        book.hand(10_000, 1, 5, Handed::Lost);
    }));
    assert!(named(|book| {
        let question = question(1);
        book.event(
            10_000,
            Event::Resumed {
                question,
                seen_ms: 0,
            },
        );
    }));
    // A device can name any question in an answer that is refused.
    assert!(!named(|book| {
        let unknown = Outcome::Closed(Closed::UnknownQuestion);
        book.answer(10_000, 9_900, 1, 5, PHONE, "phone")
            .decide(10_010, 1, 5, PHONE, unknown);
    }));
}

#[test]
fn without_a_hub_nothing_is_known_about_devices() {
    let mut book = Book::satellite();
    book.wait(10_000, 1);
    let report = compare(&[book.as_satellite()], &Options::default());
    assert_eq!((report.questions, report.without_device), (1, 1));
    assert_eq!(report.faults[0].what, What::NoHub);
    assert!(!report.audit.complete);
    let report = compare(&[], &Options::default());
    assert_eq!(report.questions, 0);
}

#[test]
fn the_second_hub_is_named() {
    let mut other = Book::bare(SATELLITE);
    other.start(0, "0.1.1").pair(1, TABLET, "tablet");
    let mut book = Book::hub();
    book.event(5, Event::LinkUp { host: SATELLITE })
        .wait(10_000, 1);
    let report = compare(&[book.as_hub(), other.as_hub()], &Options::default());
    assert_eq!(devices(&report, 1), [PHONE]);
    assert_eq!(report.faults[0].what, What::SecondHub);
}
