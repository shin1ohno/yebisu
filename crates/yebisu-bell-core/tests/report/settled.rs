//! What a later receipt can still change, ways that were broken, and alerts
//! without a question.

use super::book::*;
use yebisu_bell_core::{
    record::{Event, PushPurpose, PushStatus, Seen},
    report::{Class, Reason, Row, What},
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

/// The device reports something that happened long after question 1.
fn heard_later(book: &mut Book) {
    book.wait(HOUR, 9)
        .ask(HOUR + 100, 9, 9, PHONE)
        .received(HOUR + 900, 9, 9, PHONE);
}

fn unopened(book: &mut Book) {
    if let Some(Event::Receipt { opened, .. }) = book.lines.last_mut().map(|line| &mut line.event) {
        *opened = false;
    }
}

#[test]
fn a_second_push_without_a_receipt_can_still_make_it_twice() {
    let mut book = asked();
    book.received(11_000, 1, 1, PHONE).ask(12_000, 2, 1, PHONE);
    let row = book.row(1);
    assert_eq!((row.class, row.settled), (Class::Arrived, false));
    let tally = book.report().totals.notices.by_question;
    assert_eq!((tally.arrived, tally.unsettled), (1, 1));
    let mut later = asked();
    later.received(11_000, 1, 1, PHONE).ask(12_000, 2, 1, PHONE);
    heard_later(&mut later);
    assert!(later.row(1).settled);
    // Two alerts stay two, whatever a third push does.
    book.received(12_800, 2, 1, PHONE).ask(14_000, 3, 1, PHONE);
    let row = book.row(1);
    assert_eq!((row.class, row.settled), (Class::Twice, true));
}

#[test]
fn a_question_is_settled_once_one_device_was_told_in_time() {
    let mut book = Book::hub();
    book.pair(2, TABLET, "tablet")
        .wait(10_000, 1)
        .ask(10_100, 1, 1, PHONE)
        .ask(10_100, 2, 1, TABLET);
    let unsettled = |book: &Book| {
        let notices = book.report().totals.notices;
        (notices.by_question.unsettled, notices.all.unsettled)
    };
    assert_eq!(unsettled(&book), (1, 2));
    book.received(11_000, 1, 1, PHONE);
    assert_eq!(unsettled(&book), (0, 1));
}

#[test]
fn a_push_that_apple_refused_or_the_hub_kept_leaves_nothing_open() {
    for (status, open) in [
        (PushStatus::Accepted, true),
        (PushStatus::Unreachable, true),
        (PushStatus::Gone, false),
        (PushStatus::Limited, false),
        (PushStatus::Rejected, false),
        (PushStatus::Skipped, false),
    ] {
        let mut book = Book::hub();
        book.wait(10_000, 1)
            .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
            .terminal(10_250, 1)
            .result(10_300, 1, PHONE, status);
        let row = book.row(1);
        assert_eq!(row.class, Class::NotNeeded, "{status:?}");
        assert_eq!(row.settled, !open, "{status:?}");
    }
    // The first attempt may have arrived although the second was refused.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_200, PushPurpose::Ask, 1, 1, PHONE)
        .result(15_200, 1, PHONE, PushStatus::Unreachable)
        .sent(15_300, PushPurpose::Ask, 1, 1, PHONE)
        .result(15_400, 1, PHONE, PushStatus::Gone);
    assert!(!book.row(1).settled);
    // Nobody knows what became of an attempt without a result.
    book.lines.truncate(book.lines.len() - 1);
    assert!(!book.row(1).settled);
}

#[test]
fn only_the_note_that_it_ended_does_not_settle_the_notice() {
    let mut book = asked();
    let gone = (PHONE, TRUE);
    book.terminal(12_000, 1).gone(12_100, 2, 1, PHONE).receipt(
        12_900,
        12_800,
        Seen::Received,
        2,
        1,
        gone,
    );
    let row = book.row(1);
    assert_eq!(
        judged(&row),
        (Class::NotNeeded, Some(Reason::EndedOnTheWay))
    );
    assert!(!row.settled, "the first notice may still come");
    heard_later(&mut book);
    assert!(book.row(1).settled);
}

/// A wrong clock of the hub, or lines from before the push, settle nothing.
#[test]
fn a_device_is_heard_only_in_lines_after_the_push() {
    let mut book = Book::bare(HUB);
    book.wall_off = 7 * 24 * 3_600_000;
    book.start(0, "0.1.1")
        .pair(1, PHONE, "phone")
        .wait(1_000, 9)
        .ask(1_100, 9, 9, PHONE)
        .received(1_900, 9, 9, PHONE);
    // The device goes by the hub's clock, which is a week ahead.
    if let Some(Event::Receipt { offset_ms, .. }) =
        book.lines.last_mut().map(|line| &mut line.event)
    {
        *offset_ms = 7 * 24 * 3_600_000;
    }
    book.wall_off = 0;
    book.wait(10_000, 1).ask(10_200, 1, 1, PHONE);
    assert!(!book.row(1).settled);
}

#[test]
fn a_way_that_was_broken_is_not_excused_by_a_quick_owner() {
    let quick = |status, reason| {
        let mut book = Book::hub();
        book.wait(10_000, 1)
            .kept(10_010, 1, 1, PHONE, status, reason)
            .terminal(12_000, 1);
        book
    };
    for (status, reason) in [
        (PushStatus::Gone, "token_gone"),
        (PushStatus::Limited, "queue_full"),
        (PushStatus::Rejected, "payload"),
    ] {
        let row = quick(status, reason).row(1);
        assert_eq!(judged(&row), (Class::Never, Some(Reason::NotSent)));
        assert_eq!(row.push_reason.as_deref(), Some(reason));
        assert!(row.settled);
    }
    // Not sent because it had ended: that is what the rule is for.
    let row = quick(PushStatus::Skipped, "closed").row(1);
    assert_eq!(
        judged(&row),
        (Class::NotNeeded, Some(Reason::EndedBeforeSent))
    );
    // The device registered a new token, and a push went out before the end.
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .kept(10_010, 1, 1, PHONE, PushStatus::Gone, "token_gone")
        .sent(11_000, PushPurpose::Ask, 2, 1, PHONE)
        .terminal(11_010, 1);
    assert_eq!(book.row(1).class, Class::NotNeeded);
}

#[test]
fn the_earliest_answer_of_apple_counts_whatever_the_order_of_the_pushes() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .sent(10_100, PushPurpose::Ask, 1, 1, PHONE)
        .ask(10_200, 2, 1, PHONE)
        .terminal(11_000, 1)
        .result(12_000, 1, PHONE, PushStatus::Unreachable);
    assert_eq!(
        judged(&book.row(1)),
        (Class::Never, Some(Reason::AcceptedByApple))
    );
}

#[test]
fn an_alert_without_a_question_is_reported_but_has_no_time() {
    let mut book = asked();
    book.received(11_000, 1, 1, PHONE);
    unopened(&mut book);
    let row = book.row(1);
    assert_eq!(judged(&row), (Class::Never, Some(Reason::NotOpened)));
    assert_eq!((row.received, row.notice), (1, None));
    assert_eq!(row.reported.unwrap().ms, 1_050);
    // An impossible time is a fault of the device, also in such a receipt.
    if let Some(Event::Receipt { offset_ms, .. }) =
        book.lines.last_mut().map(|line| &mut line.event)
    {
        *offset_ms = -604_800_000;
    }
    let faults = book.report().faults;
    assert_eq!((faults[0].what, faults[0].amount), (What::DeviceClock, 1));
}

#[test]
fn a_device_that_was_there_is_not_called_offline() {
    let reason = |change: fn(&mut Book)| {
        let mut book = asked();
        change(&mut book);
        book.row(1).reason.unwrap()
    };
    assert_eq!(reason(|_| {}), Reason::AcceptedByApple);
    assert_eq!(
        reason(|book| {
            book.receipt(16_000, 15_000, Seen::Shown, 1, 1, (PHONE, TRUE));
        }),
        Reason::NoAlertReceipt
    );
    assert_eq!(
        reason(|book| {
            book.answer(16_000, 15_900, 1, 5, PHONE, "app");
        }),
        Reason::NoAlertReceipt
    );
    // Another device, or a notice that was only removed, says nothing about it.
    assert_eq!(
        reason(|book| {
            book.answer(16_000, 15_900, 1, 5, TABLET, "app").receipt(
                16_000,
                15_000,
                Seen::Cleared,
                1,
                1,
                (PHONE, TRUE),
            );
        }),
        Reason::AcceptedByApple
    );
}
