//! Independent review of the report: classes, times and faults that look better
//! than the records allow, and things that are left out in silence.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "report/book.rs"]
#[allow(dead_code)]
mod book;

use book::*;
use std::time::Instant;
use yebisu_bell_core::{
    desk::Closed,
    record::{EndedBy, Event, PushPurpose, PushStatus, Seen},
    report::{Class, Ended, MAX_LINES, Options, Reason, Record, Report, Role, What, compare},
};

fn both(hub: &Book, there: &Book) -> Report {
    compare(&[hub.as_hub(), there.as_satellite()], &Options::default())
}

fn unopened(book: &mut Book) {
    if let Some(Event::Receipt { opened, .. }) = book.lines.last_mut().map(|line| &mut line.event) {
        *opened = false;
    }
}

/// A hub that starts once with its clock a week ahead and is corrected a moment
/// later. Its own lines still prove that the iPhone was paired when the
/// satellite asked: it was pushed to and it answered with receipts.
#[test]
#[ignore = "finding: one line of the hub with a clock ahead removes all later rows of satellites"]
fn one_wrong_time_of_the_hub_does_not_remove_every_row_of_a_satellite() {
    let mut there = Book::satellite();
    let mut hub = Book::bare(HUB);
    hub.wall_off = 7 * 24 * 3_600_000;
    hub.start(0, "0.1.1");
    hub.wall_off = 0;
    hub.pair(1_000, PHONE, "phone")
        .event(1_500, Event::LinkUp { host: SATELLITE });
    for number in 1..=20 {
        let at = u64::from(number) * HOUR;
        there.wait(at, number);
        hub.ask(at + 300, number, number, PHONE)
            .received(at + 30_000, number, number, PHONE);
    }
    let report = both(&hub, &there);
    assert_eq!((report.questions, report.without_device), (20, 0));
    assert_eq!(report.rows.len(), 20);
    assert_eq!(report.totals.notices.all.late, 20);
}

/// The satellite's clock is an hour slow and the iPhone was paired half an hour
/// before it asked. The hub's pushes to the iPhone are on record.
#[test]
#[ignore = "finding: a slow satellite clock removes the row of a device that was pushed to"]
fn a_device_that_was_pushed_to_has_a_row_whatever_the_satellites_clock_says() {
    let mut there = Book::satellite_with_clock(-3_600_000);
    there.wait(3 * HOUR, 1);
    let mut hub = Book::bare(HUB);
    hub.start(0, "0.1.1");
    hub.event(100, Event::LinkUp { host: SATELLITE })
        .pair(3 * HOUR - HOUR / 2, PHONE, "phone")
        .ask(3 * HOUR + 300, 1, 1, PHONE);
    let report = both(&hub, &there);
    assert_eq!(report.without_device, 0);
    assert!(row(&report, 1, PHONE).is_some());
}

/// "A `never` has no delay, so read the times together with the share."
#[test]
#[ignore = "finding: a never/not_opened row counts as a measured, fast notice"]
fn a_notice_without_content_is_not_a_fast_notice() {
    let mut book = Book::hub();
    book.pair(2, TABLET, "tablet")
        .wait(10_000, 1)
        .ask(10_100, 1, 1, PHONE)
        .ask(10_100, 2, 1, TABLET)
        .received(10_400, 1, 1, PHONE);
    unopened(&mut book);
    book.received(19_000, 2, 1, TABLET);
    let report = book.report();
    let phone = row(&report, 1, PHONE).unwrap();
    assert_eq!(
        (phone.class, phone.reason),
        (Class::Never, Some(Reason::NotOpened))
    );
    let totals = &report.totals;
    assert_eq!(totals.wait_to_first_notice.max_ms, Some(9_000));
    let every = &totals.wait_to_notice;
    assert_eq!((every.measured, every.missing), (1, 1));
}

/// "False while a receipt could still arrive and change the class."
#[test]
#[ignore = "finding: a not_needed row says settled although a receipt can make it late"]
fn a_row_that_a_receipt_can_still_make_late_is_not_settled() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
        .terminal(10_250, 1)
        .result(10_300, 1, PHONE, PushStatus::Accepted);
    let before = book.row(1);
    assert_eq!(before.class, Class::NotNeeded);
    book.received(40_000, 1, 1, PHONE);
    assert_eq!(book.row(1).class, Class::Late);
    assert!(!before.settled);
}

/// The last word of the device is older than the question. Only the satellite's
/// slow clock makes it look newer.
#[test]
#[ignore = "finding: settled compares the satellite clock with the hub clock"]
fn a_slow_clock_does_not_settle_a_missing_receipt() {
    let mut there = Book::satellite_with_clock(-3_600_000);
    there.wait(3 * HOUR, 1);
    let mut hub = Book::hub();
    hub.event(100, Event::LinkUp { host: SATELLITE })
        .wait(3 * HOUR - HOUR / 2, 9)
        .ask(3 * HOUR - HOUR / 2 + 100, 9, 9, PHONE)
        .received(3 * HOUR - HOUR / 2 + 500, 9, 9, PHONE)
        .ask(3 * HOUR + 300, 1, 1, PHONE);
    let row = row(&both(&hub, &there), 1, PHONE).unwrap();
    assert_eq!(row.reason, Some(Reason::AcceptedByApple));
    assert!(!row.settled);
}

/// When every source has gone, the origin writes one gap named `sources` and
/// withdraws all questions (`Step::Source(None)` in origin/task.rs).
#[test]
#[ignore = "finding: the gap named sources that the origin writes is not known"]
fn a_gap_of_all_sources_is_the_program_giving_up() {
    let mut book = Book::hub();
    book.wait(10_000, 1).gap(12_000, "sources").end(
        12_000,
        1,
        EndedBy::AgentGone,
        Closed::Withdrawn,
    );
    let row = book.row(1);
    assert_eq!(row.ended.unwrap().by, Ended::Program);
    assert_eq!(
        (row.class, row.reason),
        (Class::Never, Some(Reason::ProgramStopped))
    );
}

/// A push the hub could not send, because the device has no token any more, is
/// as broken as one Apple refuses: "the way was broken, not unneeded".
#[test]
#[ignore = "finding: no_token counts as not_needed when the terminal is quick"]
fn a_device_without_a_token_is_not_excused_by_a_quick_owner() {
    let mut book = Book::hub();
    let kept = [
        Event::PushSent {
            push: push(1),
            purpose: PushPurpose::Ask,
            question: Some(question(1)),
            device: PHONE,
            attempt: 0,
        },
        Event::PushResult {
            push: push(1),
            device: PHONE,
            attempt: 0,
            status: PushStatus::Gone,
            reason: Some("no_token".to_owned()),
            took_ms: 0,
        },
    ];
    book.wait(10_000, 1);
    for event in kept {
        book.event(10_010, event);
    }
    book.terminal(18_000, 1);
    let row = book.row(1);
    assert_eq!(row.push_reason.as_deref(), Some("no_token"));
    assert_eq!(
        (row.class, row.reason),
        (Class::Never, Some(Reason::NotSent))
    );
}

/// The hub knew that the satellite was cut off. That the owner sat at the
/// terminal and was quick does not mean that a notice could have come.
#[test]
#[ignore = "finding: a link that is down counts as not_needed when the terminal is quick"]
fn a_link_that_was_down_is_not_excused_by_a_quick_owner() {
    let mut there = Book::satellite();
    there.wait(10_000, 1).terminal(18_000, 1);
    let mut hub = Book::hub();
    hub.event(100, Event::LinkUp { host: SATELLITE })
        .event(5_000, Event::LinkDown { host: SATELLITE })
        .event(60_000, Event::LinkUp { host: SATELLITE });
    let row = row(&both(&hub, &there), 1, PHONE).unwrap();
    assert_eq!(
        (row.class, row.reason),
        (Class::Never, Some(Reason::LinkDown))
    );
}

/// "Nothing is left out in silence."
#[test]
#[ignore = "finding: faults beyond 500 are dropped in silence"]
fn the_list_of_faults_does_not_end_without_a_word() {
    let mut hub = Book::hub();
    for number in 1..=600_u64 {
        hub.gap(number * 1_000, "herdr")
            .gap(number * 1_000 + 1, "codex");
    }
    let mut kept = 0;
    hub.lines.retain(|line| {
        kept += 1;
        kept <= 2 || line.seq % 2 == 0
    });
    let mut there = Book::satellite();
    there.wait(10_000, 1).terminal(11_000, 1);
    there.lines.remove(1);
    let report = both(&hub, &there);
    assert!(!report.records[1].whole);
    let missing = report
        .faults
        .iter()
        .filter(|fault| fault.what == What::Missing);
    let named: Vec<_> = missing.clone().map(|fault| fault.record.as_str()).collect();
    assert!(named.contains(&"mini"), "the satellite's hole is not named");
    assert_eq!(missing.map(|fault| fault.amount).sum::<u64>(), 601);
}

/// A hole took the lines of the wait and of its pushes, but not the receipt.
#[test]
#[ignore = "finding: a question known only by its receipt is not counted as no_wait"]
fn a_question_only_a_receipt_tells_of_is_counted() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .ask(10_100, 1, 1, PHONE)
        .received(10_900, 1, 1, PHONE)
        .terminal(30_000, 1);
    book.lines.drain(2..5);
    let report = book.report();
    assert_eq!(report.questions, 0);
    let faults: Vec<_> = report.faults.iter().map(|fault| fault.what).collect();
    assert!(faults.contains(&What::NoWait), "{faults:?}");
}

/// The device says that the person saw and pressed the question at 2 s. The row
/// then must not say that no receipt came.
#[test]
#[ignore = "finding: a row with a press says that no receipt came"]
fn a_device_that_showed_the_question_is_not_called_offline() {
    let mut book = Book::hub();
    let phone = (PHONE, TRUE);
    book.wait(10_000, 1)
        .ask(10_100, 1, 1, PHONE)
        .receipt(12_100, 12_000, Seen::Pressed, 1, 1, phone)
        .answer(12_100, 12_000, 1, 5, PHONE, "notice")
        .applied(12_110, 1, 5, PHONE);
    let row = book.row(1);
    assert_eq!(row.pressed.unwrap().ms, 2_000);
    assert_ne!(row.reason, Some(Reason::AcceptedByApple));
}

/// `since` chooses "by the time they were asked", and a row says when that was.
#[test]
#[ignore = "finding: since and until compare the time of the line, not asked_ms"]
fn the_range_uses_the_time_that_the_row_shows() {
    let mut book = Book::hub();
    book.lead = 5_000;
    book.wait(10_000, 1);
    let options = Options {
        until_ms: Some(T0 + 8_000),
        ..Options::default()
    };
    let asked = book.row(1).asked_ms;
    assert_eq!(asked, i64::try_from(T0 + 5_000).unwrap());
    let report = compare(&[book.as_hub()], &options);
    assert_eq!(report.questions, 1);
}

/// A size limit that is checked after parsing does not limit anything. The end
/// of a file without a line feed is parsed whole, and every number in it takes
/// 16 times its size in memory; the same bytes with a line feed are refused.
#[test]
#[ignore = "finding: the end of a file is parsed before its size is checked"]
fn the_end_of_a_file_is_measured_before_it_is_parsed() {
    let mut file = b"{\"seq\":1,\"x\":[0".to_vec();
    file.extend(b",0".repeat(4 << 20));
    let time = |file: &[u8]| {
        let start = Instant::now();
        Record::new(Role::Hub, "pro-dev").read(file);
        start.elapsed()
    };
    let tail = time(&file);
    file.push(b'\n');
    let line = time(&file);
    assert!(tail < 3 * line, "{tail:?} instead of about {line:?}");
}

/// "Give the whole record even for one week." Once a record is too long, the
/// newest lines are the ones that are not read, and with them the week.
#[test]
#[ignore = "finding: beyond MAX_LINES the newest lines are dropped"]
fn a_record_that_is_too_long_still_reports_the_last_week() {
    let mut book = Book::hub();
    for at in 0..u64::try_from(MAX_LINES).unwrap() {
        book.gap(1_000 + at, "herdr");
    }
    let asked = 24 * HOUR;
    book.wait(asked, 1)
        .ask(asked + 100, 1, 1, PHONE)
        .received(asked + 60_000, 1, 1, PHONE);
    let options = Options {
        since_ms: Some(T0 + asked - HOUR),
        ..Options::default()
    };
    let report = compare(&[book.as_hub()], &options);
    assert_eq!(report.questions, 1);
}
