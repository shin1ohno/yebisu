//! Counts, shares, percentiles and the honesty of small numbers.

use super::book::*;
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    record::{EndedBy, Handed, PushStatus},
    report::{Report, Share, Tally},
};

/// `delays[i]` is when question `i + 1` arrived on the iPhone; `None` never.
fn week(delays: &[Option<u64>]) -> Book {
    let mut book = Book::hub();
    for (number, delay) in (1..).zip(delays) {
        let at = u64::from(number) * 60_000;
        book.wait(at, number).ask(at + 100, number, number, PHONE);
        if let Some(delay) = delay {
            book.received(at + delay, number, number, PHONE);
        }
    }
    book
}

fn close(value: Option<f64>, expected: f64) {
    let value = value.expect("a number");
    assert!((value - expected).abs() < 1e-9, "{value} is not {expected}");
}

#[test]
fn few_questions_give_counts_and_a_wide_interval() {
    let delays: Vec<_> = (0..10).map(|n| (n < 8).then_some(1_000)).collect();
    let report = week(&delays).report();
    let Tally {
        arrived,
        never,
        share,
        ..
    } = report.totals.notices.by_question;
    assert_eq!((arrived, never), (8, 2));
    assert_eq!((share.count, share.of, share.percent), (8, 10, None));
    // Wilson for 8 of 10: 49.0 to 94.3 %, in whole percent for so few.
    close(share.low_percent, 49.0);
    close(share.high_percent, 94.0);
}

#[test]
fn enough_questions_give_a_percentage() {
    let delays: Vec<_> = (0..62).map(|n| (n < 58).then_some(1_000)).collect();
    let share = week(&delays).report().totals.notices.by_question.share;
    close(share.percent, 93.5);
    // Computed separately with 1.959963985.
    close(share.low_percent, 84.6);
    close(share.high_percent, 97.5);
}

#[test]
fn a_single_miss_never_rounds_to_all() {
    let mut delays = vec![Some(1_000); 2_500];
    delays[7] = None;
    let share = week(&delays).report().totals.notices.by_question.share;
    assert_eq!((share.count, share.of), (2_499, 2_500));
    close(share.percent, 99.9);
}

#[test]
fn two_devices_do_not_double_the_evidence() {
    let mut book = Book::hub();
    book.pair(2, TABLET, "tablet");
    for number in 1..=20_u16 {
        let at = u64::from(number) * 60_000;
        book.wait(at, number)
            .ask(at + 100, number, number, PHONE)
            .ask(at + 100, 100 + number, number, TABLET)
            .received(at + 900, number, number, PHONE);
        if number <= 10 {
            book.received(at + 950, 100 + number, number, TABLET);
        }
    }
    let notices = book.report().totals.notices;
    assert_eq!(
        (notices.by_question.arrived, notices.by_question.rows),
        (20, 20)
    );
    assert_eq!(
        (notices.all.arrived, notices.all.rows, notices.all.questions),
        (30, 40, 20)
    );
    let phone = notices.by_kind.iter().find(|group| group.kind == "phone");
    let tablet = notices.by_kind.iter().find(|group| group.kind == "tablet");
    assert_eq!(phone.unwrap().tally.arrived, 20);
    assert_eq!(
        (tablet.unwrap().tally.arrived, tablet.unwrap().tally.never),
        (10, 10)
    );
    assert_eq!(notices.by_device.len(), 2);
    assert_eq!(notices.by_device[0].device, Some(PHONE));
    // 30 of 40, but as wide as 15 of 20.
    close(notices.all.share.percent, 75.0);
    close(notices.all.share.low_percent, 53.1);
    close(notices.all.share.high_percent, 88.8);
}

#[test]
fn percentiles_are_values_that_were_measured() {
    let delays: Vec<_> = (1..=20).map(|n| Some(n * 200)).collect();
    let times = week(&delays).report().totals.wait_to_notice;
    assert_eq!((times.measured, times.missing, times.unsure), (20, 0, 0));
    assert_eq!(times.median_ms, Some(2_000));
    assert_eq!(times.p90_ms, Some(3_600));
    assert_eq!(times.p95_ms, Some(3_800));
    assert_eq!(times.max_ms, Some(4_000));
    // With few values the high percentiles would only repeat the longest.
    let times = week(&[Some(500), None, Some(700)])
        .report()
        .totals
        .wait_to_notice;
    assert_eq!((times.measured, times.missing), (2, 1));
    assert_eq!(
        (times.median_ms, times.p90_ms, times.p95_ms),
        (Some(500), None, None)
    );
    assert_eq!(times.max_ms, Some(700));
    let times = week(&[]).report().totals.wait_to_notice;
    assert_eq!((times.median_ms, times.max_ms), (None, None));
}

/// Three questions a device answered, one of the terminal, one lost.
fn answers() -> Report {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .ask(10_100, 1, 1, PHONE)
        .received(11_000, 1, 1, PHONE)
        .answer(15_200, 15_000, 1, 1, PHONE, "watch")
        .applied(15_250, 1, 1, PHONE)
        .wait(20_000, 2)
        .answer(25_300, 25_000, 2, 2, PHONE, "phone")
        .applied(25_400, 2, 2, PHONE)
        .wait(30_000, 3)
        .answer(35_100, 35_000, 3, 3, PHONE, "watch")
        .commit(35_110, 3, 3, PHONE)
        .hand(35_120, 3, 3, Handed::Lost)
        .decide(35_120, 3, 3, PHONE, Outcome::Lost)
        .end(35_120, 3, EndedBy::Terminal, Closed::AnsweredAtTerminal)
        .wait(40_000, 4)
        .terminal(42_000, 4)
        .answer(43_000, 42_900, 4, 4, PHONE, "watch")
        .decide(
            43_010,
            4,
            4,
            PHONE,
            Outcome::Closed(Closed::AnsweredAtTerminal),
        )
        // The same press again: one refusal.
        .decide(
            43_500,
            4,
            4,
            PHONE,
            Outcome::Closed(Closed::AnsweredAtTerminal),
        )
        .answer(44_000, 43_900, 77, 5, PHONE, "watch")
        .decide(
            44_010,
            77,
            5,
            PHONE,
            Outcome::Closed(Closed::UnknownQuestion),
        )
        .wait(50_000, 5)
        .answer(51_000, 50_900, 5, 6, PHONE, "phone")
        .decide(51_010, 5, 6, PHONE, Outcome::NeedsMoreTrust);
    book.report()
}

#[test]
fn presses_are_followed_to_the_agent() {
    let report = answers();
    let totals = &report.totals;
    // 15 000 to 15 250, 25 000 to 25 400, 35 000 to 35 110.
    assert_eq!(totals.press_to_decision.measured, 3);
    assert_eq!(totals.press_to_decision.median_ms, Some(250));
    assert_eq!(totals.press_to_decision.max_ms, Some(400));
    // The lost answer did not make the agent go on.
    assert_eq!(totals.press_to_resume.measured, 2);
    assert_eq!(totals.press_to_resume.median_ms, Some(550));
    assert_eq!(totals.press_to_resume.max_ms, Some(700));
    assert_eq!(totals.wait_to_resume.max_ms, Some(5_700));
    let first = row(&report, 1, PHONE).unwrap();
    assert_eq!(first.pressed.unwrap().ms, 5_000);
    assert_eq!(first.answer_received.unwrap().ms, 5_200);
    assert_eq!(first.decided.unwrap().ms, 5_250);
    assert_eq!(first.handed_over.unwrap().ms, 5_260);
    assert_eq!(first.resumed.unwrap().ms, 5_550);
    assert_eq!(first.surface.as_deref(), Some("watch"));
    let lost = row(&report, 3, PHONE).unwrap();
    assert_eq!((lost.handed, lost.resumed), (Some(Handed::Lost), None));
    let refused = row(&report, 5, PHONE).unwrap();
    assert_eq!(refused.outcome, Some(Outcome::NeedsMoreTrust));
    assert_eq!(refused.handed, None);
}

#[test]
fn a_press_without_any_clock_of_the_device_is_not_measured() {
    let mut book = Book::hub();
    book.wait(20_000, 2)
        .answer(25_300, 25_000, 2, 2, PHONE, "phone")
        .applied(25_400, 2, 2, PHONE);
    let totals = book.report().totals;
    assert_eq!(
        (
            totals.press_to_decision.measured,
            totals.press_to_decision.missing
        ),
        (0, 1)
    );
    assert_eq!(totals.wait_to_resume.median_ms, Some(5_700));
}

#[test]
fn answers_are_counted_by_surface_and_end() {
    let answers = answers().totals.answers;
    assert_eq!((answers.applied, answers.lost, answers.unknown), (2, 1, 0));
    let surfaces: Vec<_> = answers
        .surfaces
        .iter()
        .map(|surface| (surface.name.as_str(), surface.share.count, surface.share.of))
        .collect();
    assert_eq!(
        surfaces,
        [("terminal", 2, 4), ("phone", 1, 4), ("watch", 1, 4)]
    );
    let ends = answers.ends;
    assert_eq!((ends.device, ends.terminal, ends.open), (2, 2, 1));
    let refused = answers.refused;
    assert_eq!(
        (
            refused.late,
            refused.answered_at_terminal,
            refused.unknown_question
        ),
        (2, 1, 1)
    );
    assert_eq!((refused.needs_more_trust, refused.changed), (1, 0));
}

#[test]
fn a_share_of_nothing_is_empty() {
    let mut book = Book::hub();
    book.wait(10_000, 1).terminal(10_050, 1);
    let tally = book.report().totals.notices.by_question;
    assert_eq!((tally.not_needed, tally.rows), (1, 1));
    assert_eq!(tally.share, Share::default());
}

#[test]
fn the_best_device_decides_for_the_question() {
    let mut book = Book::hub();
    book.pair(2, TABLET, "tablet")
        .wait(10_000, 1)
        .ask(10_100, 1, 1, PHONE)
        .result(10_150, 2, TABLET, PushStatus::Gone)
        .received(11_000, 1, 1, PHONE)
        // Not needed on the tablet, but the iPhone was told and heard nothing.
        .wait(20_000, 2)
        .ask(20_100, 3, 2, PHONE)
        .terminal(21_000, 2);
    let notices = book.report().totals.notices;
    assert_eq!(
        (notices.by_question.arrived, notices.by_question.never),
        (1, 1)
    );
    assert_eq!(notices.all.not_needed, 1);
}

#[test]
fn the_first_notice_is_the_one_that_reached_the_owner() {
    let mut book = Book::hub();
    book.pair(2, TABLET, "tablet")
        .wait(10_000, 1)
        .ask(10_100, 1, 1, PHONE)
        .ask(10_100, 2, 1, TABLET)
        .received(11_000, 1, 1, PHONE)
        .received(HOUR, 2, 1, TABLET)
        .wait(20_000, 2)
        .ask(20_100, 3, 2, PHONE)
        .wait(30_000, 3)
        .terminal(30_010, 3);
    let totals = book.report().totals;
    let first = totals.wait_to_first_notice;
    assert_eq!(
        (first.measured, first.missing, first.max_ms),
        (1, 1, Some(1_000))
    );
    let every = totals.wait_to_notice;
    assert_eq!((every.measured, every.missing), (2, 2));
    assert_eq!(every.max_ms, Some(3_590_000));
}
