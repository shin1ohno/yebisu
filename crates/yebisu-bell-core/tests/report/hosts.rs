//! Two hosts: where a satellite's question belongs in the hub's record, and
//! what can be said about answers when each host has only its own lines.

use super::{book::*, random::Dice};
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    record::{Event, Handed, Line},
    report::{Broken, Class, Options, Reason, Report, compare},
};

fn both(hub: &Book, there: &Book) -> Report {
    compare(&[hub.as_hub(), there.as_satellite()], &Options::default())
}

fn linked() -> Book {
    let mut hub = Book::hub();
    hub.event(100, Event::LinkUp { host: SATELLITE });
    hub
}

fn found(report: &Report) -> Vec<(Broken, bool)> {
    let found = report.audit.found.iter();
    found.map(|found| (found.broken, found.certain)).collect()
}

/// The link was down when the satellite asked, and came back half an hour later.
#[test]
fn devices_that_could_have_been_told_have_a_row() {
    let mut there = Book::satellite();
    there.wait(HOUR, 1);
    let mut hub = linked();
    hub.pair(200, TABLET, "tablet")
        .event(HOUR - 60_000, Event::LinkDown { host: SATELLITE })
        // Paired when it was asked, and gone when the hub heard of it.
        .revoke(HOUR + 60_000, TABLET)
        .event(HOUR + 1_800_000, Event::LinkUp { host: SATELLITE })
        .ask(HOUR + 1_800_100, 1, 1, PHONE)
        // Paired after the hub had heard of it, so after it was asked.
        .pair(HOUR + 1_900_000, WATCH, "phone")
        .ask(HOUR + 1_900_100, 2, 1, WATCH);
    let report = both(&hub, &there);
    let tablet = row(&report, 1, TABLET).unwrap();
    assert_eq!(
        (tablet.class, tablet.reason),
        (Class::Never, Some(Reason::LinkDown))
    );
    assert!(row(&report, 1, PHONE).is_some());
    assert_eq!(row(&report, 1, WATCH), None);
}

/// One run of the hub had its clock in 1970, long after the question. No line
/// of the hub names the question, so only the clocks can place it.
#[test]
fn a_run_with_a_wrong_clock_does_not_move_a_question() {
    let mut there = Book::satellite();
    there.wait(HOUR, 1);
    let mut hub = linked();
    hub.pair(200, TABLET, "tablet")
        .revoke(2 * HOUR, TABLET)
        .stop(3 * HOUR);
    hub.wall_off = -i64::try_from(T0).unwrap();
    hub.start(4 * HOUR, "0.1.1");
    hub.wall_off = 0;
    hub.pair(5 * HOUR, WATCH, "phone")
        .event(5 * HOUR, Event::LinkUp { host: SATELLITE });
    let report = both(&hub, &there);
    assert!(row(&report, 1, TABLET).is_some());
    assert!(row(&report, 1, PHONE).is_some());
    assert_eq!(row(&report, 1, WATCH), None);
}

#[test]
fn a_quick_owner_is_an_excuse_only_while_the_hub_could_hear() {
    let class = |change: fn(&mut Book)| {
        let mut there = Book::satellite();
        there.wait(10_000, 1).terminal(12_000, 1);
        let mut hub = linked();
        change(&mut hub);
        let row = row(&both(&hub, &there), 1, PHONE).unwrap();
        (row.class, row.reason.unwrap())
    };
    let fine = (Class::NotNeeded, Reason::EndedBeforeSent);
    assert_eq!(class(|_| {}), fine);
    assert_eq!(
        class(|hub| {
            hub.stop(5_000);
        }),
        (Class::Never, Reason::HubDown)
    );
    // The link was down for a moment, but the hub still heard of the question
    // and had the push ready when it ended.
    assert_eq!(
        class(|hub| {
            let closed = yebisu_bell_core::record::PushStatus::Skipped;
            hub.event(9_000, Event::LinkDown { host: SATELLITE })
                .event(11_900, Event::LinkUp { host: SATELLITE })
                .kept(12_000, 1, 1, PHONE, closed, "closed");
        }),
        fine
    );
}

/// The hub passes one answer on; `there` has whatever the test writes.
fn passed_on(told: Option<Outcome>, change: fn(&mut Book)) -> Report {
    let mut hub = linked();
    hub.ask(10_100, 1, 1, PHONE)
        .answer(20_000, 19_900, 1, 5, PHONE, "notice");
    if let Some(told) = told {
        hub.decide(20_200, 1, 5, PHONE, told);
    }
    let mut there = Book::satellite();
    there.wait(10_000, 1);
    change(&mut there);
    both(&hub, &there)
}

#[test]
fn an_answer_that_nobody_followed_makes_the_audit_incomplete() {
    let quiet: fn(&mut Book) = |_| {};
    let goes_on: fn(&mut Book) = |there| {
        there.wait(20_000 + 122_000, 2);
    };
    // The record of the other host ends before it could have the answer.
    assert!(!passed_on(None, quiet).audit.complete);
    assert!(!passed_on(Some(Outcome::Unknown), quiet).audit.complete);
    // It goes on without it: the answer never got there.
    assert!(passed_on(None, goes_on).audit.complete);
    assert!(passed_on(Some(Outcome::Unknown), goes_on).audit.complete);
    // It was refused, so nothing was accepted anywhere.
    for refused in [
        Outcome::HostUnreachable,
        Outcome::Closed(Closed::AnsweredAtTerminal),
        Outcome::Unauthorized,
    ] {
        assert!(
            passed_on(Some(refused), quiet).audit.complete,
            "{refused:?}"
        );
    }
    assert!(
        passed_on(None, |there| {
            there
                .answer(20_050, 19_900, 1, 5, PHONE, "notice")
                .applied(20_060, 1, 5, PHONE);
        })
        .audit
        .complete
    );
}

#[test]
fn a_copy_that_ends_too_early_does_not_accuse_the_program() {
    // Copied before the answer: that it was accepted cannot be seen yet.
    let report = passed_on(Some(Outcome::Applied), |_| {});
    assert_eq!(found(&report), [(Broken::AppliedWithoutCommit, false)]);
    assert_eq!((report.audit.wrong, report.audit.unproven), (0, 1));
    assert!(!report.audit.complete);
    // The record goes on without it: now it is certain.
    let report = passed_on(Some(Outcome::Applied), |there| {
        there.wait(HOUR, 2);
    });
    assert_eq!(found(&report), [(Broken::AppliedWithoutCommit, true)]);
    assert!(report.audit.complete);
}

#[test]
fn only_answers_in_the_range_make_the_audit_incomplete() {
    let mut hub = linked();
    hub.ask(10_100, 1, 1, PHONE);
    let there = Book::satellite();
    let complete = |since: u64| {
        let options = Options {
            since_ms: Some(T0 + since),
            ..Options::default()
        };
        let records = [hub.as_hub(), there.as_satellite()];
        compare(&records, &options).audit.complete
    };
    assert!(!complete(10_000));
    assert!(complete(20_000));
}

#[test]
fn an_answer_handed_over_late_is_wrong_unless_the_agent_did_not_take_it() {
    let after_the_end = |result| {
        let mut book = Book::hub();
        book.wait(10_000, 1)
            .answer(20_000, 19_900, 1, 5, PHONE, "phone")
            .commit(20_010, 1, 5, PHONE)
            .terminal(20_020, 1)
            .hand(23_000, 1, 5, result);
        let report = book.report();
        (found(&report), report.audit.wrong, report.audit.unproven)
    };
    let certain = |certain| vec![(Broken::AfterEnd, certain)];
    assert_eq!(after_the_end(Handed::Applied), (certain(true), 1, 0));
    // The program does not know whether the agent took it.
    assert_eq!(after_the_end(Handed::Unknown), (certain(false), 0, 1));
    assert_eq!(after_the_end(Handed::Lost), (Vec::new(), 0, 0));
}

/// The end of a question proves enough, also when the line that asked is lost.
#[test]
fn a_lost_wait_does_not_hide_that_the_question_had_ended() {
    let mut book = Book::hub();
    book.wait(10_000, 1)
        .terminal(15_000, 1)
        .answer(20_000, 19_900, 1, 5, PHONE, "phone")
        .commit(20_010, 1, 5, PHONE);
    book.lines.remove(2);
    assert_eq!(found(&book.report()), [(Broken::AfterEnd, true)]);
}

#[test]
fn a_removal_during_the_way_to_the_host_cannot_be_excluded() {
    let accepted = |at: u64, passed_on: bool| {
        let mut there = Book::satellite();
        there
            .wait(10_000, 1)
            .answer(at, 19_900, 1, 5, PHONE, "phone")
            .applied(at + 10, 1, 5, PHONE);
        let mut hub = linked();
        hub.ask(10_300, 1, 1, PHONE);
        if passed_on {
            hub.answer(19_950, 19_900, 1, 5, PHONE, "phone");
        }
        hub.revoke(20_000, PHONE);
        found(&both(&hub, &there))
    };
    assert_eq!(accepted(19_980, true), [(Broken::RevokedDevice, false)]);
    assert_eq!(accepted(18_000, false), []);
    // The hub had it in time, but the host accepted it far too late.
    assert_eq!(accepted(60_000, true), [(Broken::RevokedDevice, true)]);
    assert_eq!(accepted(60_000, false), [(Broken::RevokedDevice, true)]);
}

/// The satellite's clock was set back an hour that day, so no clock can tell.
/// The order of the hub's lines is enough.
#[test]
fn a_removal_before_the_hub_had_the_answer_needs_no_clock() {
    let mut there = Book::satellite();
    there.wait(10_000, 1);
    there.wall_off = -3_600_000;
    there
        .wait(2 * HOUR, 2)
        .answer(3 * HOUR + 50, 3 * HOUR - 100, 2, 5, PHONE, "phone")
        .applied(3 * HOUR + 60, 2, 5, PHONE);
    let mut hub = linked();
    hub.ask(10_100, 1, 1, PHONE)
        .ask(2 * HOUR + 100, 2, 2, PHONE)
        .revoke(2 * HOUR + 60_000, PHONE)
        .answer(3 * HOUR, 3 * HOUR - 100, 2, 5, PHONE, "phone");
    assert_eq!(found(&both(&hub, &there)), [(Broken::RevokedDevice, true)]);
}

/// The satellite's clock is an hour ahead. The first question of the day shows
/// that, and the second one, which the hub never names, is placed by it.
#[test]
fn a_wrong_clock_of_a_satellite_is_corrected_by_what_the_day_shows() {
    let mut there = Book::satellite_with_clock(3_600_000);
    there
        .wait(HOUR, 1)
        .answer(HOUR + 9_050, HOUR + 8_900, 1, 5, PHONE, "phone")
        .applied(HOUR + 9_060, 1, 5, PHONE)
        .wait(3 * HOUR, 2);
    let mut hub = linked();
    hub.ask(HOUR + 100, 1, 1, PHONE)
        .answer(HOUR + 9_000, HOUR + 8_900, 1, 5, PHONE, "phone")
        .pair(3 * HOUR - 1_800_000, TABLET, "tablet")
        .pair(3 * HOUR + 1_800_000, WATCH, "phone");
    let report = both(&hub, &there);
    assert!(row(&report, 2, TABLET).is_some());
    assert_eq!(row(&report, 2, WATCH), None);
}

/// The same, for a whole run with a wrong clock before or after the question.
#[test]
fn a_long_run_with_a_wrong_clock_does_not_move_a_question() {
    let run = |hub: &mut Book, at: u64, off: i64| {
        hub.wall_off = off;
        hub.start(at, "0.1.1");
        for turn in 0..40 {
            hub.gap(at + turn, "herdr");
        }
        hub.wall_off = 0;
    };
    let asked = |hub: Book| {
        let mut there = Book::satellite();
        there.wait(3 * HOUR, 1);
        let report = both(&hub, &there);
        [PHONE, TABLET, WATCH].map(|device| row(&report, 1, device).is_some())
    };
    let work = |hub: &mut Book, at: u64| {
        for turn in 0..60 {
            hub.gap(at + turn, "herdr");
        }
    };
    // A week ahead until the clock was set, long before the question.
    let mut hub = Book::bare(HUB);
    run(&mut hub, 0, 7 * 24 * 3_600_000);
    hub.pair(HOUR, PHONE, "phone").pair(HOUR, TABLET, "tablet");
    work(&mut hub, 2 * HOUR);
    hub.pair(4 * HOUR, WATCH, "phone");
    assert_eq!(asked(hub), [true, true, false]);
    // In 1970 after the question.
    let mut hub = Book::hub();
    hub.pair(200, TABLET, "tablet");
    work(&mut hub, HOUR);
    hub.revoke(4 * HOUR, TABLET);
    run(&mut hub, 5 * HOUR, -i64::try_from(T0).unwrap());
    hub.pair(6 * HOUR, WATCH, "phone");
    assert_eq!(asked(hub), [true, true, false]);
}

fn in_order(mut book: Book) -> Book {
    book.lines.sort_by_key(|line| line.at_ms);
    for (seq, line) in (1..).zip(&mut book.lines) {
        line.seq = seq;
    }
    book
}

/// Answers around the removal of the device, with a clock of the satellite that
/// nobody corrects. Every wrong one is listed, and none is wrongly certain.
#[test]
fn a_removal_is_judged_right_across_two_clocks() {
    let (mut certain, mut unproven) = (0, 0);
    for seed in 0..400 {
        let mut dice = Dice::new(seed + 20_000);
        let off = i64::try_from(dice.below(1_800)).unwrap() - 900;
        let mut there = Book::satellite_with_clock(off);
        let mut hub = linked();
        let removed = 300_000 + dice.below(400_000);
        hub.event(removed, Event::DeviceRevoked { device: PHONE });
        let mut wrong = Vec::new();
        for number in 1..=8_u16 {
            let at = u64::from(number) * 100_000;
            let link = 5 + dice.below(200);
            // Many answers come close to the removal.
            let pressed = if dice.percent(50) {
                (removed - 1_500 + dice.below(3_000)).max(at + 1_000)
            } else {
                at + 1_000 + dice.below(60_000)
            };
            there
                .wait(at, number)
                .answer(pressed + link, pressed, number, number, PHONE, "notice")
                .applied(pressed + link + 1, number, number, PHONE);
            hub.ask(at + link, number, number, PHONE);
            if dice.percent(80) {
                hub.answer(pressed, pressed - 1, number, number, PHONE, "notice");
            }
            if pressed + link + 1 > removed {
                wrong.push(question(number));
            }
        }
        let report = both(&in_order(hub), &in_order(there));
        let listed = &report.audit.found;
        for question in &wrong {
            assert!(
                listed.iter().any(|found| found.question == *question),
                "seed {seed}: {question} is not listed"
            );
        }
        for found in listed {
            assert_eq!(found.broken, Broken::RevokedDevice, "seed {seed}");
            if found.certain {
                assert!(wrong.contains(&found.question), "seed {seed}: {found:?}");
                certain += 1;
            } else {
                unproven += 1;
            }
        }
    }
    assert!(certain > 500 && unproven > 10, "{certain} {unproven}");
}

/// Whatever is missing at the end of a copied record, the report never says
/// that it checked everything, and never accuses the program because of it.
#[test]
fn a_shorter_copy_of_a_record_is_noticed() {
    let mut shorter = 0;
    for seed in 0..300 {
        let mut dice = Dice::new(seed + 70_000);
        let mut there = Book::satellite_with_clock(i64::try_from(dice.below(900)).unwrap() - 450);
        let mut hub = linked();
        for number in 1..=6_u16 {
            let at = u64::from(number) * 100_000 + dice.below(50_000);
            there.wait(at, number);
            hub.ask(at + 20, number, number, PHONE);
            if dice.percent(60) {
                hub.answer(at + 9_000, at + 8_900, number, number, PHONE, "notice")
                    .decide(at + 9_300, number, number, PHONE, Outcome::Applied);
                there
                    .answer(at + 9_050, at + 8_900, number, number, PHONE, "notice")
                    .applied(at + 9_100, number, number, PHONE);
            } else {
                there.terminal(at + 9_000, number);
            }
        }
        let (hub, mut there) = (in_order(hub), in_order(there));
        let whole = both(&hub, &there).audit;
        assert!(whole.complete && whole.found.is_empty(), "seed {seed}");
        let keep = 1 + usize::try_from(dice.below(there.lines.len() as u64 - 1)).unwrap();
        let cut = there.lines.split_off(keep);
        let matters = |line: &Line| {
            matches!(
                line.event,
                Event::Wait { .. }
                    | Event::AnswerReceived { .. }
                    | Event::Committed { .. }
                    | Event::HandedOver { .. }
                    | Event::AnswerDecided { .. }
            )
        };
        let audit = both(&hub, &there).audit;
        if cut.iter().any(matters) {
            assert!(!audit.complete, "seed {seed}: {keep} lines");
            shorter += 1;
        }
        assert_eq!(audit.wrong, 0, "seed {seed}: {audit:?}");
    }
    assert!(shorter > 200, "{shorter}");
}
