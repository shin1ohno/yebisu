//! Damaged records, restarts, and the records of other hosts.

use super::book::*;
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    record::{EndedBy, Event, Handed, Seen},
    report::{Class, Ended, Fault, Options, Reason, Record, Report, Role, Span, What, compare},
};

fn read(file: &str) -> Report {
    let mut record = Record::new(Role::Hub, "pro-dev");
    record.read(file.as_bytes());
    compare(&[record], &Options::default())
}

fn faults(report: &Report) -> Vec<(What, Option<u64>, u64)> {
    let found = report.faults.iter();
    found
        .map(
            |Fault {
                 what,
                 after_seq,
                 amount,
                 ..
             }| (*what, *after_seq, *amount),
        )
        .collect()
}

/// Seven lines: start, pairing, a question that arrived and was answered at
/// the terminal.
fn book() -> Book {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .ask(10_200, 1, 1, PHONE)
        .received(11_000, 1, 1, PHONE)
        .terminal(20_000, 1);
    book
}

#[test]
fn a_file_reads_as_its_lines() {
    let report = read(&book().file());
    assert_eq!(report, book().report());
    assert_eq!(report.rows[0].class, Class::Arrived);
    assert!(report.faults.is_empty());
    let record = &report.records[0];
    assert_eq!((record.lines, record.starts, record.crashes), (7, 1, 0));
    assert!(record.whole && record.hub && report.audit.complete);
    assert_eq!(record.host, Some(HUB));
}

#[test]
fn a_missing_line_is_reported_where_it_was() {
    let mut book = book();
    // The receipt is gone. The row may not pretend that nothing is wrong.
    book.lines.remove(5);
    let report = read(&book.file());
    assert_eq!(faults(&report), [(What::Missing, Some(5), 1)]);
    assert_eq!(report.rows[0].class, Class::Never);
    assert!(!report.records[0].whole && !report.audit.complete);
}

#[test]
fn a_damaged_line_counts_once() {
    let file = book().file();
    let mut lines: Vec<&str> = file.lines().collect();
    lines[5] = "{\"seq\":6,\"at_ms\":17";
    assert_eq!(
        faults(&read(&lines.join("\n"))),
        [(What::Unreadable, Some(5), 1)]
    );
    // Two damaged lines, and one more is gone.
    let mut lines: Vec<&str> = file.lines().collect();
    lines[2] = "\u{0}\u{0}";
    lines[3] = "{\"seq\":4,\"event\":\"something_new\"}";
    lines.remove(4);
    // Its receipt and its end remain, but not when it was asked.
    assert_eq!(
        faults(&read(&lines.join("\n"))),
        [
            (What::NoWait, None, 1),
            (What::Unreadable, Some(2), 2),
            (What::Missing, Some(2), 1)
        ]
    );
    // The first line is damaged, and nothing else.
    let mut lines: Vec<&str> = file.lines().collect();
    lines[0] = "{}";
    assert_eq!(
        faults(&read(&lines.join("\n"))),
        [(What::Unreadable, None, 1)]
    );
    // The last line is damaged.
    let cut = &file[..file.len() - 40];
    let report = read(cut);
    assert_eq!(faults(&report), [(What::Torn, Some(6), 1)]);
    assert_eq!(report.rows[0].ended, None);
}

#[test]
fn a_line_that_is_too_long_is_not_parsed() {
    let mut book = book();
    book.gap(21_000, &"x".repeat(20_000)).gap(22_000, "herdr");
    let report = read(&book.file());
    assert_eq!(faults(&report), [(What::Unreadable, Some(7), 1)]);
    assert_eq!(report.records[0].gaps, 1);
}

#[test]
fn a_line_with_an_impossible_time_is_damaged() {
    let mut book = book();
    book.lines[6].at_ms = u64::MAX;
    assert_eq!(faults(&book.report()), [(What::Unreadable, Some(6), 1)]);
}

#[test]
fn a_crash_cuts_a_line_and_the_next_run_uses_its_number() {
    // What the program leaves: half a line, a line feed, its own gap with the
    // number of the half line, and the next start.
    let mut torn = book();
    let half = "{\"seq\":8,\"at_ms\":1798\n";
    let mut next = Book::bare(HUB);
    next.start(30_000, "0.1.1");
    next.lines.clear();
    next.gap(30_000, "record");
    next.lines[0].seq = 8;
    let start = Event::Start {
        host: HUB,
        version: "0.1.1".to_owned(),
    };
    next.event(30_010, start);
    for line in &mut next.lines {
        line.epoch = yebisu_bell_core::id::Epoch::from_bytes([9; 16]);
    }
    let report = read(&(torn.file() + half + &next.file()));
    assert_eq!(faults(&report), [(What::Torn, Some(7), 1)]);
    let record = &report.records[0];
    assert!(record.whole, "nothing that happened is missing");
    assert_eq!(
        (record.starts, record.crashes, record.stopped_ms),
        (2, 1, 10_010)
    );
    // The same gap without a torn line means that lines were lost.
    torn.gap(30_000, "record");
    let report = torn.report();
    assert_eq!(faults(&report), [(What::Unwritten, Some(7), 1)]);
    assert!(!report.audit.complete);
}

#[test]
fn lines_given_twice_count_once() {
    let file = book().file();
    let report = read(&(file.clone() + &file));
    assert_eq!(faults(&report), [(What::Repeated, Some(7), 7)]);
    assert_eq!(report.rows, book().report().rows);
    assert!(report.audit.complete && report.audit.found.is_empty());
}

#[test]
fn a_record_that_begins_late_says_so() {
    let mut book = book();
    book.lines.drain(..2);
    let report = book.report();
    assert_eq!(
        faults(&report),
        [(What::NoPairing, None, 1), (What::BeginsLate, None, 2)]
    );
    assert_eq!(report.rows[0].class, Class::Arrived);
}

#[test]
fn a_numbering_can_start_over_but_not_go_back() {
    let mut book = book();
    book.stop(30_000).start(40_000, "0.1.2").wait(50_000, 2);
    for (seq, line) in (1..).zip(&mut book.lines[8..]) {
        line.seq = seq;
    }
    let report = book.report();
    assert!(report.faults.is_empty());
    assert_eq!(report.records[0].renumbered, 1);
    assert_eq!(
        (report.records[0].crashes, report.records[0].stopped_ms),
        (0, 10_000)
    );
    book.lines[8].seq = 5;
    book.lines[9].seq = 6;
    assert_eq!(faults(&book.report()), [(What::Disorder, Some(8), 1)]);
}

/// Question 1 on the satellite, whose clock is `off` ms ahead of the hub's.
fn linked(off: i64) -> (Book, Book) {
    let mut there = Book::satellite_with_clock(off);
    there.wait(10_000, 1);
    let mut hub = Book::hub();
    hub.event(100, Event::LinkUp { host: SATELLITE })
        .ask(10_300, 1, 1, PHONE)
        .received(11_000, 1, 1, PHONE);
    (hub, there)
}

fn both(hub: &Book, there: &Book) -> Report {
    compare(&[hub.as_hub(), there.as_satellite()], &Options::default())
}

#[test]
fn a_satellites_question_is_matched_with_the_hubs_pushes() {
    let (mut hub, mut there) = linked(0);
    hub.answer(20_000, 19_900, 1, 5, PHONE, "watch")
        .decide(20_120, 1, 5, PHONE, Outcome::Applied);
    there
        .answer(20_050, 19_900, 1, 5, PHONE, "watch")
        .applied(20_060, 1, 5, PHONE);
    let report = both(&hub, &there);
    let row = row(&report, 1, PHONE).unwrap();
    assert_eq!(
        (row.class, row.host_name.as_str()),
        (Class::Arrived, "mini")
    );
    // The hub heard of the answer 50 ms earlier than the satellite, and of the
    // question 300 ms later: the clocks are at most that far apart.
    let notice = Span {
        ms: 1_000,
        low_ms: 1_000 - 300,
        high_ms: 1_000 + 50,
    };
    assert_eq!(row.notice, Some(notice));
    assert_eq!(row.resumed, Some(Span::exact(10_360)));
    assert_eq!(
        (row.handed, row.ended.unwrap().by),
        (Some(Handed::Applied), Ended::Device)
    );
    assert!(report.audit.complete && report.audit.found.is_empty());
    assert_eq!(report.totals.answers.applied, 1);
    assert_eq!(report.totals.press_to_resume.max_ms, Some(460));
    assert!(report.faults.is_empty());
}

#[test]
fn without_other_evidence_two_hosts_agree_within_a_second() {
    let (hub, there) = linked(0);
    let report = both(&hub, &there);
    let notice = row(&report, 1, PHONE).unwrap().notice.unwrap();
    assert_eq!(
        (notice.ms, notice.low_ms, notice.high_ms),
        (1_000, 700, 2_000)
    );
}

#[test]
fn a_satellite_with_a_wrong_clock_cannot_make_a_notice_look_early() {
    // Its clock is ahead, so its waits seem to begin after the push.
    let (hub, there) = linked(30_000);
    let report = both(&hub, &there);
    let row = row(&report, 1, PHONE).unwrap();
    assert_eq!(
        (row.class, row.reason),
        (Class::Uncertain, Some(Reason::Clock))
    );
    assert_eq!(faults(&report), [(What::HostClock, None, 29_700)]);
    assert_eq!(report.totals.wait_to_notice.unsure, 1);
    // An answer through the hub bounds the other side: now it is known.
    let (mut hub, mut there) = linked(30_000);
    hub.answer(20_000, 19_900, 1, 5, PHONE, "phone");
    there.answer(20_100, 19_900, 1, 5, PHONE, "phone");
    let report = both(&hub, &there);
    let row = super::book::row(&report, 1, PHONE).unwrap();
    assert_eq!(row.class, Class::Arrived);
    let notice = row.notice.unwrap();
    assert!(
        notice.low_ms <= 1_000 && 1_000 <= notice.high_ms,
        "{notice:?}"
    );
}

#[test]
fn the_fastest_lines_of_a_day_bound_the_clocks() {
    // Question 1 crossed in 50 ms each way, question 2 took 5 s.
    let mut there = Book::satellite_with_clock(1_200);
    there
        .wait(10_000, 1)
        .answer(20_050, 19_900, 1, 5, PHONE, "phone")
        .wait(60_000, 2)
        .answer(75_000, 69_900, 2, 6, PHONE, "phone");
    let mut hub = Book::hub();
    hub.ask(10_050, 1, 1, PHONE)
        .received(11_000, 1, 1, PHONE)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .ask(65_000, 2, 2, PHONE)
        .received(66_000, 2, 2, PHONE)
        .answer(70_000, 69_900, 2, 6, PHONE, "phone");
    let report = both(&hub, &there);
    assert_eq!(faults(&report), [(What::HostClock, None, 1_150)]);
    // The slow question profits from what the fast one showed.
    let notice = row(&report, 2, PHONE).unwrap().notice.unwrap();
    assert_eq!((notice.low_ms, notice.high_ms), (5_950, 6_050));
}

#[test]
fn a_device_paired_after_a_satellite_asked_gets_no_row() {
    let mut there = Book::satellite();
    there.wait(10_000, 1).wait(20_000, 2);
    let mut hub = Book::hub();
    hub.pair(10_500, TABLET, "tablet");
    let report = both(&hub, &there);
    assert_eq!(row(&report, 1, TABLET), None);
    assert!(row(&report, 2, TABLET).is_some());
}

#[test]
fn a_question_that_a_hub_under_test_heard_of_is_a_trial() {
    let mut there = Book::satellite();
    there.wait(10_000, 1);
    let mut hub = Book::hub();
    hub.start(5_000, "0.1.1+trial").ask(10_100, 1, 1, PHONE);
    let report = both(&hub, &there);
    assert_eq!((report.questions, report.excluded.trial), (0, 1));
}

#[test]
fn a_press_is_timed_by_the_hub_and_not_by_the_satellite() {
    let (mut hub, mut there) = linked(800);
    there
        .answer(20_050, 20_000, 1, 5, PHONE, "watch")
        .applied(20_060, 1, 5, PHONE);
    // The hub's line about the answer is lost, the receipt of the press is not.
    hub.receipt(30_000, 20_000, Seen::Pressed, 1, 1, (PHONE, TRUE));
    let pressed = row(&both(&hub, &there), 1, PHONE).unwrap().pressed.unwrap();
    assert!(
        (pressed.low_ms..=pressed.high_ms).contains(&10_000),
        "{pressed:?}"
    );
    // The push came 500 ms before the wait, so the clocks differ at least so much.
    assert_eq!(pressed.ms, 9_200 + 500);
}

#[test]
fn a_hubs_copy_of_a_wait_is_less_exact() {
    let mut hub = Book::hub();
    hub.wait_of(10_100, 1, SATELLITE)
        .ask(10_300, 1, 1, PHONE)
        .received(12_000, 1, 1, PHONE)
        // The hub's own restart does not end the question.
        .start(13_000, "0.1.1");
    let row = hub.row(1);
    let notice = row.notice.unwrap();
    assert_eq!(
        (notice.ms, notice.low_ms, notice.high_ms),
        (1_900, 900, 2_900)
    );
    assert_eq!(row.ended, None);
}

#[test]
fn a_missing_record_of_a_host_is_named() {
    let mut hub = Book::hub();
    hub.wait_of(10_100, 1, SATELLITE)
        .ask(10_300, 1, 1, PHONE)
        .received(11_000, 1, 1, PHONE)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .decide(20_120, 1, 5, PHONE, Outcome::Applied);
    let report = hub.report();
    let row = row(&report, 1, PHONE).unwrap();
    assert_eq!(
        (row.class, row.host_name.as_str()),
        (Class::Arrived, "02020202")
    );
    assert_eq!(faults(&report), [(What::NoRecord, None, 1)]);
    assert!(!report.audit.complete);
    assert!(
        report.audit.found.is_empty(),
        "not a wrong answer, only unknown"
    );
    // With the record of the host its own line counts, not the hub's copy.
    let mut there = Book::satellite();
    there.wait(10_000, 1);
    let report = both(&hub, &there);
    let row = super::book::row(&report, 1, PHONE).unwrap();
    assert_eq!(row.sent.unwrap().ms, 300);
    assert_eq!(report.questions, 1);
    // In whatever order the records are given.
    let turned = compare(&[there.as_satellite(), hub.as_hub()], &Options::default());
    assert_eq!(turned.rows, report.rows);
}

#[test]
fn a_linked_host_is_missed_even_if_the_hub_names_no_question() {
    let mut hub = Book::hub();
    hub.event(100, Event::LinkUp { host: SATELLITE })
        .ask(10_300, 1, 1, PHONE)
        .event(20_000, Event::LinkDown { host: SATELLITE });
    let report = hub.report();
    assert_eq!(
        faults(&report),
        [(What::NoRecord, None, 1), (What::NoWait, None, 1)]
    );
    assert_eq!(report.faults[0].record, "02020202");
    assert!(!report.audit.complete);
    // A host that was unlinked before the range does not matter any more.
    let since = |ms: u64| {
        let options = Options {
            since_ms: Some(T0 + ms),
            ..Options::default()
        };
        compare(&[hub.as_hub()], &options).audit.complete
    };
    assert!(!since(15_000));
    assert!(since(20_001));
    // Nor one whose link ended with a run of the hub.
    let mut hub = Book::hub();
    hub.event(100, Event::LinkUp { host: SATELLITE })
        .start(20_000, "0.1.1")
        .stop(30_000);
    let since = |ms: u64| {
        let options = Options {
            since_ms: Some(T0 + ms),
            ..Options::default()
        };
        compare(&[hub.as_hub()], &options).audit.complete
    };
    assert!(!since(15_000));
    assert!(since(25_000));
}

#[test]
fn a_hub_restart_does_not_end_a_satellites_question() {
    let (mut hub, there) = linked(0);
    hub.start(12_000, "0.1.1")
        // After the restart it asks again: that is a second alert.
        .ask(13_000, 2, 1, PHONE)
        .received(13_600, 2, 1, PHONE);
    let report = both(&hub, &there);
    let row = row(&report, 1, PHONE).unwrap();
    assert_eq!((row.class, row.ended), (Class::Twice, None));
}

#[test]
fn a_question_the_hub_could_not_hear_of_has_its_reason() {
    let reason = |change: fn(&mut Book)| {
        let mut there = Book::satellite();
        there.wait(10_000, 1);
        let mut hub = Book::hub();
        hub.event(100, Event::LinkUp { host: SATELLITE });
        change(&mut hub);
        let report = both(&hub, &there);
        row(&report, 1, PHONE).unwrap().reason.unwrap()
    };
    assert_eq!(reason(|_| {}), Reason::NotSent);
    assert_eq!(
        reason(|hub| {
            hub.event(9_000, Event::LinkDown { host: SATELLITE });
        }),
        Reason::LinkDown
    );
    assert_eq!(
        reason(|hub| {
            hub.stop(9_000).start(60_000, "0.1.1");
        }),
        Reason::HubDown
    );
    // A crash writes no stop.
    assert_eq!(
        reason(|hub| {
            hub.start(60_000, "0.1.1");
        }),
        Reason::HubDown
    );
    // Nor does a crash that cut off a line: the next run notes that first.
    assert_eq!(
        reason(|hub| {
            hub.start(60_000, "0.1.1").gap(60_000, "record");
            let last = hub.lines.len() - 1;
            hub.lines.swap(last - 1, last);
        }),
        Reason::HubDown
    );
    // The hub is back, the link not yet.
    assert_eq!(
        reason(|hub| {
            hub.start(9_000, "0.1.1");
        }),
        Reason::LinkDown
    );
}

#[test]
fn an_expired_question_ends_by_expiry() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .end(10_000 + HOUR, 1, EndedBy::Expiry, Closed::Expired);
    let end = book.row(1).ended.unwrap();
    assert_eq!((end.by, end.after.ms), (Ended::Expiry, 3_600_000));
}

#[test]
fn receipts_other_than_the_alert_fill_their_columns() {
    let mut book = book();
    book.receipt(30_000, 15_000, Seen::Shown, 1, 1, (PHONE, TRUE))
        .receipt(30_000, 16_000, Seen::Pressed, 1, 1, (PHONE, TRUE));
    let row = book.row(1);
    assert_eq!(row.shown, Some(Span::exact(5_000)));
    assert_eq!(row.pressed, Some(Span::exact(6_000)));
    assert_eq!((row.answer_received, row.outcome), (None, None));
}
