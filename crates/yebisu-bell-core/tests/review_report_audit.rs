//! Independent review of the report: the list of answers that reached a wrong
//! or closed question. It must be empty only when that is true, so each test
//! writes a record with such an answer, or one that proves less than it says.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "report/book.rs"]
#[allow(dead_code)]
mod book;

use book::*;
use yebisu_bell_core::{
    desk::Outcome,
    record::{Event, Handed},
    report::{Broken, Options, Record, Report, Role, What, compare},
};

fn both(hub: &Book, there: &Book) -> Report {
    compare(&[hub.as_hub(), there.as_satellite()], &Options::default())
}

fn linked() -> Book {
    let mut hub = Book::hub();
    hub.event(100, Event::LinkUp { host: SATELLITE });
    hub
}

/// The answer was accepted in time, but somebody at the terminal was faster and
/// the program handed it over all the same: it reached a closed question.
#[test]
#[ignore = "finding: a hand-over after the question ended is not listed"]
fn an_answer_handed_over_after_the_question_ended_is_listed() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE)
        .terminal(20_020, 1)
        .hand(23_000, 1, 5, Handed::Applied);
    let audit = book.report().audit;
    assert!(audit.complete);
    assert_eq!(audit.found.len(), 1, "{audit:?}");
}

/// Only the hub's record has the revocation; the answer is in the satellite's.
#[test]
#[ignore = "finding: answers of a removed device on a satellite are not listed"]
fn a_removed_device_is_removed_for_satellites_too() {
    let mut hub = linked();
    hub.revoke(15_000, PHONE)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone");
    let mut there = Book::satellite();
    there
        .wait(10_000, 1)
        .answer(HOUR, 19_900, 1, 5, PHONE, "phone")
        .applied(HOUR + 10, 1, 5, PHONE);
    let audit = both(&hub, &there).audit;
    assert!(audit.complete);
    let found: Vec<_> = audit.found.iter().map(|found| found.broken).collect();
    assert_eq!(found, [Broken::RevokedDevice]);
}

/// The satellite's record was copied on an earlier day. The hub passed on an
/// answer for a question that copy does not have, so nobody checked it.
#[test]
#[ignore = "finding: complete is true with an old copy of a satellite record"]
fn an_old_copy_of_a_satellites_record_does_not_prove_anything() {
    let mut hub = linked();
    hub.ask(10_100, 1, 1, PHONE)
        .received(10_500, 1, 1, PHONE)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .ask(48 * HOUR + 100, 2, 2, PHONE)
        .received(48 * HOUR + 500, 2, 2, PHONE)
        .answer(48 * HOUR + 9_000, 48 * HOUR + 8_900, 2, 6, PHONE, "phone");
    let mut there = Book::satellite();
    there
        .wait(10_000, 1)
        .answer(20_050, 19_900, 1, 5, PHONE, "phone")
        .applied(20_060, 1, 5, PHONE);
    let report = both(&hub, &there);
    let missed: Vec<_> = report.faults.iter().map(|fault| fault.what).collect();
    assert_eq!(missed, [What::NoWait], "the report itself knows it");
    assert_eq!(report.audit.checked, 1);
    assert!(!report.audit.complete, "{:?}", report.audit);
}

/// Every line names its run. A lost `start` line must not hide that the run
/// that accepted the answer never asked the question.
#[test]
#[ignore = "finding: the epoch of the lines is not compared"]
fn an_answer_in_the_next_run_is_listed_without_its_start_line() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .start(15_000, "0.1.1")
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .applied(20_010, 1, 5, PHONE);
    assert_ne!(book.lines[2].epoch, book.lines[4].epoch);
    book.lines.remove(3);
    let audit = book.report().audit;
    assert_eq!(audit.found.len(), 1, "{audit:?}");
}

/// The disk returns the last line of a run damaged but complete, with its line
/// feed. The program had synced it and had acted on it. The next run counts on
/// from the line before, writes its own `gap` and takes the number again
/// (`Writer::open` in the origin package).
fn damaged_last_line() -> Report {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE)
        .hand(20_020, 1, 5, Handed::Applied);
    let mut file = book.file().into_bytes();
    let at = file.len() - 20;
    file[at] = 0xff;
    let used = book.lines.pop().unwrap().seq;
    let mut next = Book::bare(HUB);
    next.gap(30_000, "record");
    next.lines[0].seq = used;
    next.start(30_010, "0.1.1");
    file.extend_from_slice(next.file().as_bytes());
    let mut record = Record::new(Role::Hub, "pro-dev");
    record.read(&file);
    compare(&[record], &Options::default())
}

#[test]
#[ignore = "finding: a damaged complete line counts as torn, the record as whole"]
fn a_complete_line_that_is_damaged_was_not_cut_off_by_a_crash() {
    let report = damaged_last_line();
    assert_eq!(report.totals.answers.unfinished, 1, "the line is gone");
    let faults: Vec<_> = report.faults.iter().map(|fault| fault.what).collect();
    assert!(!faults.contains(&What::Torn), "{faults:?}");
    assert!(!report.records[0].whole);
    assert!(!report.audit.complete);
}

/// `applied` told to a device needs an acceptance, whoever wrote the line.
#[test]
fn what_the_device_was_told_is_checked_across_records() {
    let mut hub = linked();
    hub.answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .decide(20_100, 1, 5, PHONE, Outcome::Applied);
    let mut there = Book::satellite();
    there
        .wait(10_000, 1)
        .answer(20_050, 19_900, 1, 5, PHONE, "phone");
    let audit = both(&hub, &there).audit;
    assert_eq!(audit.found[0].broken, Broken::AppliedWithoutCommit);
    there.applied(20_060, 1, 5, PHONE);
    let audit = both(&hub, &there).audit;
    assert!(audit.complete && audit.found.is_empty());
}
