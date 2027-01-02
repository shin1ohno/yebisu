//! Every class and every reason of a row, each from the smallest record.

use super::book::*;
use yebisu_bell_core::{
    desk::Closed,
    record::{EndedBy, Event, PushPurpose, PushStatus, Seen},
    report::{Class, Ended, Reason, Row, Span, What, text},
};

fn judged(row: &Row) -> (Class, Option<Reason>) {
    (row.class, row.reason)
}

/// Question 1 is asked at 10 s, pushed 200 ms later and accepted by Apple.
fn asked() -> Book {
    let mut book = Book::hub();
    book.wait(10_000, 1).ask(10_200, 1, 1, PHONE);
    book
}

#[test]
fn a_notice_is_measured_on_the_hosts_clock() {
    let mut book = asked();
    // The phone's clock is 90 s ahead, and the receipt comes a second late.
    let ahead = Watch {
        offset_ms: -90_000,
        error_ms: 40,
    };
    book.receipt(12_400, 11_400, Seen::Received, 1, 1, (PHONE, ahead));
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Arrived, None));
    let notice = Span {
        ms: 1_400,
        low_ms: 1_360,
        high_ms: 1_440,
    };
    assert_eq!(row.notice, Some(notice));
    assert_eq!(row.sent, Some(Span::exact(200)));
    assert_eq!(row.reported, Some(Span::exact(2_400)));
    assert_eq!((row.pushes, row.received), (1, 1));
    assert_eq!(row.apple, Some(PushStatus::Accepted));
    assert_eq!(row.asked_ms, i64::try_from(T0 + 10_000).unwrap());
    assert_eq!(
        (row.host_name.as_str(), row.agent.as_str()),
        ("pro-dev", "claude")
    );
    assert!(row.settled && !row.clock_conflict);
}

#[test]
fn the_wait_begins_when_the_source_saw_it() {
    let mut book = Book::hub();
    book.lead = 3_000;
    book.wait(10_000, 1).ask(10_200, 1, 1, PHONE);
    book.received(17_500, 1, 1, PHONE);
    let row = book.row(1);
    assert_eq!(row.notice.unwrap().ms, 10_500);
    assert_eq!(row.class, Class::Late);
}

#[test]
fn the_limit_is_ten_seconds_and_errors_do_not_help() {
    let class = |delay: u64, error_ms: u64| {
        let mut book = asked();
        let watch = Watch {
            offset_ms: 5_000,
            error_ms,
        };
        let was = 10_000 + delay;
        book.receipt(was + 60_000, was, Seen::Received, 1, 1, (PHONE, watch));
        judged(&book.row(1))
    };
    assert_eq!(class(10_000, 0), (Class::Arrived, None));
    assert_eq!(class(10_001, 0), (Class::Late, None));
    // Probably in time, but not certainly.
    assert_eq!(class(9_900, 200), (Class::Uncertain, Some(Reason::Clock)));
    assert_eq!(class(10_100, 200), (Class::Uncertain, Some(Reason::Clock)));
    assert_eq!(class(9_700, 200), (Class::Arrived, None));
    // An error above the limit proves nothing about a short delay.
    assert_eq!(
        class(1_000, 12_000),
        (Class::Uncertain, Some(Reason::Clock))
    );
    // But three hours are late whatever the clock says.
    assert_eq!(class(3 * HOUR, 12_000), (Class::Late, None));
}

#[test]
fn a_receipt_that_came_back_in_time_proves_the_notice() {
    let mut book = asked();
    // The offset is nonsense: the phone claims to have been alerted last week.
    let broken = Watch {
        offset_ms: -604_800_000,
        error_ms: 5,
    };
    let device_ms = T0 + 10_900;
    book.receipt(11_000, 10_900, Seen::Received, 1, 1, (PHONE, broken));
    if let Some(Event::Receipt {
        device_ms: said, ..
    }) = book.lines.last_mut().map(|line| &mut line.event)
    {
        *said = device_ms;
    }
    let row = book.row(1);
    assert_eq!(row.class, Class::Arrived);
    assert!(row.clock_conflict);
    let notice = row.notice.unwrap();
    assert_eq!((notice.low_ms, notice.high_ms), (200, 1_000));
    let faults = book.report().faults;
    assert_eq!(faults.len(), 1);
    assert_eq!((faults[0].what, faults[0].amount), (What::DeviceClock, 1));
}

#[test]
fn the_same_receipt_twice_is_one_alert() {
    let mut book = asked();
    book.received(11_000, 1, 1, PHONE);
    // Sent again an hour later, with a clock measured anew and worse.
    let anew = Watch {
        offset_ms: 0,
        error_ms: 300,
    };
    book.receipt(HOUR, 11_000, Seen::Received, 1, 1, (PHONE, anew));
    let row = book.row(1);
    assert_eq!((row.class, row.received), (Class::Arrived, 1));
    assert_eq!(row.notice.unwrap().error_ms(), 0);
}

#[test]
fn a_second_attempt_with_the_same_number_is_not_a_second_alert() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
        .result(15_200, 1, PHONE, PushStatus::Unreachable)
        .sent(15_300, PushPurpose::Ask, 1, 1, PHONE)
        .result(15_400, 1, PHONE, PushStatus::Accepted)
        .received(15_700, 1, 1, PHONE);
    let row = book.row(1);
    assert_eq!(
        (row.class, row.pushes, row.received),
        (Class::Arrived, 1, 1)
    );
    assert_eq!(row.apple, Some(PushStatus::Accepted));
    assert_eq!(row.sent, Some(Span::exact(200)));
}

#[test]
fn two_alerts_for_one_question_are_twice() {
    let mut book = asked();
    book.received(11_000, 1, 1, PHONE)
        .ask(12_000, 2, 1, PHONE)
        .received(12_800, 2, 1, PHONE);
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Twice, None));
    assert_eq!((row.pushes, row.received), (2, 2));
    assert_eq!(row.notice.unwrap().ms, 1_000);
}

#[test]
fn a_second_push_that_was_not_received_is_not_twice() {
    let mut book = asked();
    book.ask(12_000, 2, 1, PHONE).received(12_800, 2, 1, PHONE);
    let row = book.row(1);
    assert_eq!(
        (row.class, row.pushes, row.received),
        (Class::Arrived, 2, 1)
    );
}

#[test]
fn a_notice_that_could_not_be_opened_did_not_arrive() {
    let mut book = asked();
    book.received(11_000, 1, 1, PHONE);
    if let Some(Event::Receipt { opened, .. }) = book.lines.last_mut().map(|line| &mut line.event) {
        *opened = false;
    }
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Never, Some(Reason::NotOpened)));
    assert_eq!(row.received, 1);
    // A second one that opened is still a second alert.
    book.ask(12_000, 2, 1, PHONE).received(12_500, 2, 1, PHONE);
    let row = book.row(1);
    assert_eq!((row.class, row.notice.unwrap().ms), (Class::Twice, 2_500));
}

#[test]
fn an_offline_device_is_never_because_apple_accepted_it() {
    let mut book = asked();
    book.terminal(10_000 + HOUR, 1);
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Never, Some(Reason::AcceptedByApple)));
    assert!(!row.settled, "the receipt may still come");
    assert_eq!(row.ended.unwrap().by, Ended::Terminal);
}

#[test]
fn a_missing_receipt_is_final_once_the_device_reported_something_later() {
    let mut book = asked();
    book.wait(HOUR, 2)
        .ask(HOUR + 200, 2, 2, PHONE)
        .received(HOUR + 900, 2, 2, PHONE);
    assert!(book.row(1).settled);
    assert_eq!(book.row(1).class, Class::Never);
    // A receipt about something earlier does not settle it.
    let mut book = Book::hub();
    book.wait(5_000, 9)
        .ask(5_100, 9, 9, PHONE)
        .wait(10_000, 1)
        .ask(10_200, 1, 1, PHONE)
        .receipt(HOUR, 5_600, Seen::Received, 9, 9, (PHONE, TRUE));
    assert!(!book.row(1).settled);
}

#[test]
fn a_receipt_days_later_still_counts_with_a_larger_error() {
    let mut book = asked();
    let days = 3 * 24 * HOUR;
    let watch = Watch {
        offset_ms: 700,
        error_ms: 50,
    };
    book.receipt(days, 11_500, Seen::Received, 1, 1, (PHONE, watch));
    let row = book.row(1);
    assert_eq!(row.class, Class::Arrived);
    let notice = row.notice.unwrap();
    assert_eq!(notice.ms, 1_500);
    // 50 ms, and 10 parts per million of three days; never before the push.
    assert_eq!(notice.high_ms, 1_500 + 50 + 2_591);
    assert_eq!(notice.low_ms, 200);
    assert_eq!(
        row.reported.unwrap().ms,
        i64::try_from(days - 10_000).unwrap()
    );
}

#[test]
fn what_apple_said_is_the_reason() {
    let reason = |status| {
        let mut book = Book::hub();
        book.wait(10_000, 1)
            .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
            .result(10_300, 1, PHONE, status);
        book.row(1)
    };
    for status in [PushStatus::Gone, PushStatus::Rejected, PushStatus::Limited] {
        let row = reason(status);
        assert_eq!(judged(&row), (Class::Never, Some(Reason::RefusedByApple)));
        assert_eq!(row.apple, Some(status));
        assert!(row.settled, "no receipt can come");
    }
    assert_eq!(
        reason(PushStatus::Gone).push_reason.as_deref(),
        Some("BadDeviceToken")
    );
    assert_eq!(
        reason(PushStatus::Unreachable).reason,
        Some(Reason::AppleUnreachable)
    );
    let skipped = reason(PushStatus::Skipped);
    assert_eq!(judged(&skipped), (Class::Never, Some(Reason::NotSent)));
    assert_eq!((skipped.pushes, skipped.sent), (0, None));
}

#[test]
fn a_push_that_never_left_the_hub_says_why() {
    let kept = |device| {
        let mut book = Book::hub();
        book.pair(2, WATCH, "watch").wait(10_000, 1);
        book.kept(10_010, 1, 1, device, PushStatus::Gone, "no_token");
        book
    };
    let row = kept(PHONE).row(1);
    assert_eq!(judged(&row), (Class::Never, Some(Reason::NotSent)));
    // Apple never saw it, so it did not say anything.
    assert_eq!((row.pushes, row.sent, row.apple), (0, None, None));
    assert_eq!(row.push_reason.as_deref(), Some("no_token"));
    // A watch without a token of its own shows what its iPhone shows.
    let report = kept(WATCH).report();
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.totals.notices.mirroring, 1);
}

#[test]
fn a_push_without_a_result_or_no_push_at_all() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
        .wait(20_000, 2);
    assert_eq!(judged(&book.row(1)), (Class::Never, Some(Reason::NoResult)));
    assert_eq!(judged(&book.row(2)), (Class::Never, Some(Reason::NotSent)));
}

#[test]
fn a_question_that_ended_before_apple_had_the_push_needed_no_notice() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
        .terminal(10_250, 1)
        .result(10_300, 1, PHONE, PushStatus::Accepted);
    let row = book.row(1);
    assert_eq!(
        judged(&row),
        (Class::NotNeeded, Some(Reason::EndedBeforeSent))
    );
    // Skipped by the hub for that reason: the same.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .terminal(10_250, 1)
        .result(10_300, 1, PHONE, PushStatus::Skipped);
    assert_eq!(book.row(1).class, Class::NotNeeded);
    // It came nevertheless: then it arrived.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
        .terminal(10_250, 1)
        .result(10_300, 1, PHONE, PushStatus::Accepted)
        .received(11_000, 1, 1, PHONE);
    assert_eq!(book.row(1).class, Class::Arrived);
}

#[test]
fn once_apple_answered_the_absence_counts() {
    let mut book = asked();
    book.terminal(12_000, 1);
    assert_eq!(
        judged(&book.row(1)),
        (Class::Never, Some(Reason::AcceptedByApple))
    );
    // Also when Apple refused: the way was broken, not unneeded.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
        .result(10_300, 1, PHONE, PushStatus::Gone)
        .terminal(12_000, 1);
    assert_eq!(
        judged(&book.row(1)),
        (Class::Never, Some(Reason::RefusedByApple))
    );
}

#[test]
fn the_note_that_it_ended_can_replace_the_notice() {
    let mut book = asked();
    book.terminal(12_000, 1).gone(12_100, 2, 1, PHONE).receipt(
        70_050,
        70_000,
        Seen::Received,
        2,
        1,
        (PHONE, TRUE),
    );
    assert_eq!(
        judged(&book.row(1)),
        (Class::NotNeeded, Some(Reason::EndedOnTheWay))
    );
    // Not after the limit: by then the notice was due.
    let mut book = asked();
    book.terminal(21_000, 1).gone(21_100, 2, 1, PHONE).receipt(
        70_050,
        70_000,
        Seen::Received,
        2,
        1,
        (PHONE, TRUE),
    );
    assert_eq!(judged(&book.row(1)), (Class::Never, Some(Reason::OnlyGone)));
}

#[test]
fn a_hub_that_sends_nothing_for_too_long_is_not_excused() {
    let mut book = Book::hub();
    book.wait(10_000, 1).terminal(20_001, 1);
    assert_eq!(judged(&book.row(1)), (Class::Never, Some(Reason::NotSent)));
    let mut book = Book::hub();
    book.wait(10_000, 1).terminal(20_000, 1);
    assert_eq!(book.row(1).class, Class::NotNeeded);
}

/// With 256 open questions the next one is never shown, or it takes the place of
/// one that was. Both agents wait on, and the owner has heard of neither.
#[test]
fn a_question_without_room_was_missed() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .end(10_001, 1, EndedBy::NoRoom, Closed::Withdrawn)
        // A stop soon after has nothing to do with it.
        .stop(10_500);
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Never, Some(Reason::NoRoom)));
    assert_eq!(row.ended.unwrap().by, Ended::NoRoom);
    let report = book.report();
    let ends = &report.totals.answers.ends;
    assert_eq!((ends.no_room, ends.program), (1, 0));
    let printed = text(&report);
    assert!(
        printed.contains("too many questions were open"),
        "{printed}"
    );
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .kept(10_010, 1, 1, PHONE, PushStatus::Skipped, "closed")
        .end(12_000, 1, EndedBy::NoRoom, Closed::Expired);
    assert_eq!(judged(&book.row(1)), (Class::Never, Some(Reason::NoRoom)));
    // Once it was shown in time, nothing was missed.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .ask(10_200, 1, 1, PHONE)
        .received(11_000, 1, 1, PHONE)
        .end(12_000, 1, EndedBy::NoRoom, Closed::Expired);
    assert_eq!(book.row(1).class, Class::Arrived);
}

#[test]
fn a_program_that_gave_up_does_not_make_a_notice_unneeded() {
    // The source missed changes and withdrew its questions.
    let mut book = Book::hub();
    book.wait(10_000, 1).gap(10_050, "claude_hook").end(
        10_060,
        1,
        EndedBy::AgentGone,
        Closed::Withdrawn,
    );
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Never, Some(Reason::ProgramStopped)));
    assert_eq!(row.ended.unwrap().by, Ended::Program);
    // Another source's gap has nothing to do with it.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .gap(10_050, "codex")
        .end(10_060, 1, EndedBy::AgentGone, Closed::Withdrawn);
    let row = book.row(1);
    assert_eq!(row.ended.unwrap().by, Ended::AgentGone);
    assert_eq!(row.class, Class::NotNeeded);
    // Nor has a gap that was over before the question was asked.
    let mut book = Book::hub();
    book.gap(9_990, "claude_hook").wait(10_000, 1).end(
        10_060,
        1,
        EndedBy::AgentGone,
        Closed::Withdrawn,
    );
    assert_eq!(book.row(1).ended.unwrap().by, Ended::AgentGone);
    // A stop withdraws first and says so afterwards.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .end(10_060, 1, EndedBy::AgentGone, Closed::Withdrawn)
        .stop(10_070);
    assert_eq!(
        judged(&book.row(1)),
        (Class::Never, Some(Reason::ProgramStopped))
    );
    // In between it may tell many devices about the end.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .end(10_060, 1, EndedBy::AgentGone, Closed::Withdrawn);
    for number in 0..40 {
        let push = 100 + number;
        book.kept(
            10_100 + u64::from(number),
            push,
            1,
            PHONE,
            PushStatus::Skipped,
            "closed",
        );
    }
    book.stop(12_000);
    assert_eq!(book.row(1).ended.unwrap().by, Ended::Program);
    // An agent that was gone long before is another matter.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .end(10_060, 1, EndedBy::AgentGone, Closed::Withdrawn)
        .stop(20_061);
    assert_eq!(book.row(1).ended.unwrap().by, Ended::AgentGone);
}

/// Somebody came back to a subagent's terminal: the question they can see there
/// is the one their phone already showed.
#[test]
fn a_question_that_takes_the_place_of_another_needs_no_notice() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .kept(10_010, 9, 1, PHONE, PushStatus::Skipped, "replaces")
        .terminal(40_000, 1);
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::NotNeeded, Some(Reason::Replaces)));
    assert_eq!(row.push_reason.as_deref(), Some("replaces"));
}

/// Somebody was at the terminal, so the devices were to be told 20 s later.
/// That is when their time starts.
#[test]
fn a_held_question_counts_from_the_moment_the_devices_are_due() {
    let mut book = Book::hub();
    book.held = 20_000;
    book.wait(10_000, 1)
        .ask(30_010, 1, 1, PHONE)
        .received(31_500, 1, 1, PHONE)
        .terminal(60_000, 1);
    let row = book.row(1);
    assert_eq!(row.class, Class::Arrived);
    assert_eq!(row.notice.unwrap().ms, 1_500);

    let mut book = Book::hub();
    book.held = 20_000;
    book.wait(10_000, 1)
        .kept(25_000, 1, 1, PHONE, PushStatus::Skipped, "closed")
        .terminal(25_000, 1);
    let row = book.row(1);
    assert_eq!(
        judged(&row),
        (Class::NotNeeded, Some(Reason::EndedBeforeSent))
    );
}

#[test]
fn a_restart_ends_the_questions_of_the_run_before() {
    let mut book = Book::hub();
    book.wait(10_000, 1).start(12_000, "0.1.1").end(
        12_010,
        1,
        EndedBy::AgentGone,
        Closed::Withdrawn,
    );
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Never, Some(Reason::ProgramStopped)));
    let end = row.ended.unwrap();
    assert_eq!((end.by, end.after), (Ended::Program, Span::exact(2_000)));
    // Every line names its run, so the `start` line itself may be lost.
    book.lines.remove(3);
    let end = book.row(1).ended.unwrap();
    assert_eq!((end.by, end.after.ms), (Ended::Program, 2_010));
    // The notice was out before the crash, so the crash is no reason.
    let mut book = asked();
    book.received(11_000, 1, 1, PHONE).start(12_000, "0.1.1");
    assert_eq!(book.row(1).class, Class::Arrived);
}

#[test]
fn a_receipt_for_a_push_without_a_line_is_uncertain() {
    let mut book = Book::hub();
    book.wait(10_000, 1).received(11_000, 77, 1, PHONE);
    assert_eq!(
        judged(&book.row(1)),
        (Class::Uncertain, Some(Reason::PushLineMissing))
    );
}

#[test]
fn a_receipt_that_contradicts_its_push_is_no_evidence() {
    let mut book = asked();
    book.pair(10_500, TABLET, "tablet")
        // The tablet reports the phone's push, and the phone another question.
        .received(11_000, 1, 1, TABLET)
        .wait(12_000, 2)
        .received(12_500, 1, 2, PHONE);
    let report = book.report();
    assert_eq!(row(&report, 1, PHONE).unwrap().class, Class::Never);
    assert_eq!(row(&report, 2, PHONE).unwrap().class, Class::Never);
    let stray = |fault: &&yebisu_bell_core::report::Fault| fault.what == What::StrayReceipts;
    assert_eq!(report.faults.iter().find(stray).unwrap().amount, 2);
}

#[test]
fn an_activity_push_is_not_a_notice() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Activity, 1, 1, PHONE)
        .received(10_600, 1, 1, PHONE);
    let row = book.row(1);
    assert_eq!((row.class, row.pushes, row.received), (Class::Never, 0, 0));
}

#[test]
fn a_clock_that_is_set_back_does_not_shorten_a_delay() {
    let mut book = Book::hub();
    book.wait(10_000, 1);
    // NTP takes the host 9 s back between the wait and the push.
    book.wall_off = -9_000;
    book.ask(20_200, 1, 1, PHONE);
    let after = Watch {
        offset_ms: -9_000,
        error_ms: 0,
    };
    book.receipt(21_100, 21_000, Seen::Received, 1, 1, (PHONE, after));
    if let Some(Event::Receipt { device_ms, .. }) =
        book.lines.last_mut().map(|line| &mut line.event)
    {
        *device_ms = T0 + 21_000;
    }
    let row = book.row(1);
    assert_eq!((row.class, row.notice.unwrap().ms), (Class::Late, 11_000));
    let moved = &book.report().faults[0];
    assert_eq!((moved.what, moved.amount), (What::ClockMoved, 9_000));
}

#[test]
fn a_clock_that_ntp_slows_a_little_did_not_move() {
    let mut book = Book::hub();
    book.wall_off = 3_000;
    book.wait(10 * HOUR, 1).wait(10 * HOUR + 1, 2);
    assert!(book.report().faults.is_empty());
}

#[test]
fn a_host_that_slept_does_not_shorten_a_delay() {
    let mut book = Book::hub();
    book.wait(10_000, 1);
    book.asleep = HOUR;
    book.ask(HOUR + 10_100, 1, 1, PHONE)
        .received(HOUR + 11_000, 1, 1, PHONE);
    let row = book.row(1);
    assert_eq!(row.class, Class::Late);
    assert_eq!(row.sent.unwrap().ms, i64::try_from(HOUR + 100).unwrap());
}
