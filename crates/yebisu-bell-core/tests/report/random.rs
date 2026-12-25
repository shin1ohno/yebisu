//! Random weeks against the slow checker, and against the truth.

use super::{book::*, slow::Slow};
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    id::DeviceId,
    record::{EndedBy, Event, Handed, PushPurpose, PushStatus, Seen},
    report::{Class, Options, compare},
};

/// xorshift64*: enough to vary tests, and the same everywhere.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16) % limit
    }

    pub fn percent(&mut self, chance: u64) -> bool {
        self.below(100) < chance
    }

    pub fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[usize::try_from(self.below(from.len() as u64)).unwrap()]
    }
}

type Act = Box<dyn FnOnce(&mut Book, u64)>;

/// Things that will happen, written down in the order of their time.
#[derive(Default)]
struct Plan(Vec<(u64, Act)>);

impl Plan {
    fn at(&mut self, at: u64, act: impl FnOnce(&mut Book, u64) + 'static) {
        self.0.push((at, Box::new(act)));
    }

    fn write(mut self) -> Book {
        self.0.sort_by_key(|(at, _)| *at);
        let mut book = Book::hub();
        for (at, act) in self.0 {
            act(&mut book, at);
        }
        book
    }
}

const STATUSES: [PushStatus; 7] = [
    PushStatus::Accepted,
    PushStatus::Accepted,
    PushStatus::Accepted,
    PushStatus::Gone,
    PushStatus::Limited,
    PushStatus::Unreachable,
    PushStatus::Skipped,
];

/// One question with pushes, receipts, an end and answers; some are wrong on
/// purpose. `number` also numbers its pushes and presses.
fn plan_question(plan: &mut Plan, dice: &mut Dice, number: u16, at: u64) {
    let answerable = dice.percent(95);
    let lifetime = dice.pick(&[30_000, HOUR]);
    if dice.percent(98) {
        plan.at(at, move |book, at| {
            book.answerable = answerable;
            book.lifetime = lifetime;
            book.wait(at, number);
        });
    }
    for (index, device) in (0..).zip([PHONE, TABLET, WATCH]) {
        for turn in 0..dice.pick(&[0_u16, 1, 1, 1, 1, 2]) {
            let pushed = number * 20 + index * 3 + turn;
            let purpose = PushPurpose::Ask;
            plan_push(plan, dice, (number, pushed, device, purpose), at + 1);
        }
        if dice.percent(25) {
            let purpose = PushPurpose::Gone;
            let pushed = number * 20 + 10 + index;
            plan_push(plan, dice, (number, pushed, device, purpose), at + 3_000);
        }
    }
    plan_look(plan, dice, number, at);
    plan_end(plan, dice, number, at);
    for turn in 0..dice.pick(&[0, 0, 1, 1, 2]) {
        plan_answer(plan, dice, number, number * 4 + turn, at);
    }
}

fn plan_push(
    plan: &mut Plan,
    dice: &mut Dice,
    (number, pushed, device, purpose): (u16, u16, DeviceId, PushPurpose),
    from: u64,
) {
    let sent = from + dice.below(2_000);
    if purpose == PushPurpose::Ask && dice.percent(8) {
        let (status, reason) = dice.pick(&[
            (PushStatus::Gone, "no_token"),
            (PushStatus::Limited, "queue_full"),
            (PushStatus::Skipped, "closed"),
        ]);
        plan.at(sent, move |book, at| {
            book.kept(at, pushed, number, device, status, reason);
        });
        return;
    }
    plan.at(sent, move |book, at| {
        book.sent(at, purpose, pushed, number, device);
    });
    if dice.percent(92) {
        let status = dice.pick(&STATUSES);
        plan.at(sent + dice.below(3_000), move |book, at| {
            book.result(at, pushed, device, status);
        });
    }
    if dice.percent(65) {
        let was = sent + dice.pick(&[0, 1, 200, 900, 5_000, 9_000, 9_999, 10_000, 40_000]);
        let opened = dice.percent(93);
        let watch = Watch {
            offset_ms: i64::try_from(dice.below(200_000)).unwrap() - 100_000,
            error_ms: 0,
        };
        for _ in 0..dice.pick(&[1, 1, 1, 2]) {
            // Below 100 s no drift is assumed, so the checker needs none.
            plan.at(was + dice.below(90_000), move |book, at| {
                book.receipt(at, was, Seen::Received, pushed, number, (device, watch));
                if let Some(Event::Receipt { opened: held, .. }) =
                    book.lines.last_mut().map(|line| &mut line.event)
                {
                    *held = opened;
                }
            });
        }
    }
}

/// Now and then the app shows a question, whatever became of its notice.
fn plan_look(plan: &mut Plan, dice: &mut Dice, number: u16, at: u64) {
    for (index, device) in (0..).zip([PHONE, TABLET, WATCH]) {
        if dice.percent(12) {
            let pushed = number * 20 + index * 3 + dice.pick(&[0, 10]);
            let was = at + 5_000 + dice.below(30_000);
            let seen = dice.pick(&[Seen::Shown, Seen::Pressed, Seen::Cleared]);
            plan.at(was + 50, move |book, at| {
                book.receipt(at, was, seen, pushed, number, (device, TRUE));
            });
        }
    }
}

fn plan_end(plan: &mut Plan, dice: &mut Dice, number: u16, at: u64) {
    let end = at + 1 + dice.pick(&[50, 1_000, 4_000, 9_998, 9_999, 10_000, 30_000, 600_000]);
    match dice.below(10) {
        0..5 => plan.at(end, move |book, at| {
            book.terminal(at, number);
        }),
        5 => plan.at(end, move |book, at| {
            book.end(at, number, EndedBy::AgentGone, Closed::Withdrawn);
        }),
        6 => {
            let source = dice.pick(&["claude_hook", "codex", "sources"]);
            plan.at(end, move |book, at| {
                book.gap(at, source)
                    .end(at + 1, number, EndedBy::AgentGone, Closed::Withdrawn);
            });
        }
        _ => {}
    }
}

fn plan_answer(plan: &mut Plan, dice: &mut Dice, number: u16, pressed: u16, at: u64) {
    let when = at + 1 + dice.pick(&[2_000, 8_000, 25_000, 35_000, 700_000]);
    let device = dice.pick(&[PHONE, TABLET]);
    // One in twenty lines names another question or another press.
    let slip = |dice: &mut Dice, value: u16| if dice.percent(5) { value + 1 } else { value };
    let (asked, received) = (slip(dice, number), dice.percent(97));
    let (kept, handed) = (slip(dice, pressed), slip(dice, pressed));
    let result = dice.pick(&[
        Handed::Applied,
        Handed::Applied,
        Handed::Started,
        Handed::Lost,
        Handed::Unknown,
    ]);
    let accepted = dice.percent(75);
    plan.at(when, move |book, at| {
        if received {
            book.answer(at, at - 100, asked, pressed, device, "watch");
        }
        if accepted {
            book.commit(at + 1, number, kept, device)
                .hand(at + 2, number, handed, result);
        } else {
            book.decide(
                at + 2,
                number,
                pressed,
                device,
                Outcome::Closed(Closed::Expired),
            );
        }
    });
}

fn random_book(seed: u64) -> Book {
    let mut dice = Dice::new(seed);
    let mut plan = Plan::default();
    plan.at(2, |book, at| {
        book.pair(at, TABLET, "tablet").pair(at, WATCH, "watch");
        // A push for the watch, so that it is a device like the others.
        book.ask(at, 60_000, 60_000, WATCH);
    });
    let mut at = 1_000;
    for number in 1..=25 {
        at += dice.below(60_000) + 1;
        plan_question(&mut plan, &mut dice, number, at);
        if dice.percent(6) {
            plan.at(at + dice.below(15_000), |book, at| {
                book.stop(at).start(at + 5, "0.1.1");
            });
        }
        if dice.percent(4) {
            plan.at(at + dice.below(15_000), |book, at| {
                book.start(at, "0.1.1");
            });
        }
        if dice.percent(5) {
            let device = dice.pick(&[PHONE, TABLET]);
            plan.at(at + dice.below(15_000), move |book, at| {
                book.revoke(at, device);
            });
            plan.at(at + 15_000 + dice.below(60_000), move |book, at| {
                book.pair(at, device, "phone");
            });
        }
    }
    plan.write()
}

/// The lines in the order of time: `write` lets one act write a moment ahead.
fn in_order(mut book: Book) -> Book {
    book.lines.sort_by_key(|line| line.at_ms);
    for (seq, line) in (1..).zip(&mut book.lines) {
        line.seq = seq;
    }
    book
}

#[test]
fn random_weeks_agree_with_the_slow_checker() {
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..400 {
        let book = in_order(random_book(seed));
        let report = book.report();
        let slow = Slow(&book.lines);
        let mut expected = Vec::new();
        for (at, asked) in slow.waits() {
            for device in slow.paired(at) {
                let (class, reason) = slow.class(at, asked, device);
                let notice = slow.notice(at, asked, device);
                let settled = slow.settled(at, asked, device);
                expected.push((asked, device, class, reason, notice, settled));
                *seen.entry((class, reason)).or_insert(0) += 1;
            }
        }
        let rows: Vec<_> = report
            .rows
            .iter()
            .map(|row| {
                let notice = row.notice.map(|span| u64::try_from(span.ms).unwrap());
                let rule = (row.class, row.reason);
                (
                    row.question,
                    row.device,
                    rule.0,
                    rule.1,
                    notice,
                    row.settled,
                )
            })
            .collect();
        assert_eq!(rows.len(), expected.len(), "seed {seed}");
        for (row, expected) in rows.iter().zip(&expected) {
            assert_eq!(row, expected, "seed {seed}");
        }
        let mut wrong: Vec<u64> = report.audit.found.iter().map(|found| found.seq).collect();
        wrong.sort_unstable();
        assert_eq!(wrong, slow.wrong(), "seed {seed}");
        let tally = report.totals.notices.all;
        let count = |wanted| {
            expected
                .iter()
                .filter(|(_, _, class, ..)| *class == wanted)
                .count()
        };
        assert_eq!(tally.arrived as usize, count(Class::Arrived), "seed {seed}");
        assert_eq!(
            tally.not_needed as usize,
            count(Class::NotNeeded),
            "seed {seed}"
        );
        assert_eq!(tally.rows as usize, expected.len(), "seed {seed}");
        let open = expected.iter().filter(|(.., settled)| !settled).count();
        assert_eq!(tally.unsettled as usize, open, "seed {seed}");
    }
    // The weeks must reach every rule that needs no damage and no second host.
    println!("{seen:?}");
    assert_eq!(seen.len(), 15, "{seen:?}");
}

#[test]
fn a_removed_line_is_always_noticed() {
    for seed in 0..60 {
        let mut dice = Dice::new(seed + 9_000);
        let mut book = in_order(random_book(seed));
        let last = book.lines.len() as u64 - 1;
        book.lines
            .remove(usize::try_from(dice.below(last)).unwrap());
        let report = book.report();
        assert!(!report.audit.complete && !report.records[0].whole);
        assert!(!report.faults.is_empty());
    }
}

/// A satellite and a phone with clocks of their own. What the report calls
/// certain must be true, whatever the clocks say.
#[test]
fn certain_classes_are_true_across_clocks() {
    let mut classes = std::collections::BTreeMap::new();
    for seed in 0..600 {
        let mut dice = Dice::new(seed + 50_000);
        let off = i64::try_from(dice.below(1_800)).unwrap() - 900;
        let mut there = Book::satellite_with_clock(off);
        let mut hub = Book::hub();
        let mut truth = Vec::new();
        for number in 1..=12_u16 {
            let at = u64::from(number) * 100_000;
            there.wait(at, number);
            let sent = at + 20 + dice.below(400);
            let was = sent + dice.pick(&[300, 2_000, 8_500, 9_300, 9_900, 10_400, 30_000]);
            let error_ms = dice.below(400);
            // The device knows its offset only to within `error_ms`.
            let miss = i64::try_from(dice.below(2 * error_ms + 1)).unwrap()
                - i64::try_from(error_ms).unwrap();
            let clock = 5_000_i64;
            hub.ask(sent, number, number, PHONE);
            let back = was + 30 + dice.below(20_000);
            let watch = Watch {
                offset_ms: clock,
                error_ms,
            };
            hub.receipt(back, was, Seen::Received, number, number, (PHONE, watch));
            if let Some(Event::Receipt { offset_ms, .. }) =
                hub.lines.last_mut().map(|line| &mut line.event)
            {
                *offset_ms += miss;
            }
            if dice.percent(30) {
                hub.answer(back + 10, back, number, number, PHONE, "phone");
                there.answer(back + 40, back, number, number, PHONE, "phone");
            }
            truth.push(i64::try_from(was - at).unwrap());
        }
        let hub = in_order(hub);
        let report = compare(&[hub.as_hub(), there.as_satellite()], &Options::default());
        for (number, delay) in (1..).zip(truth) {
            let row = row(&report, number, PHONE).unwrap();
            let notice = row.notice.unwrap();
            assert!(
                (notice.low_ms..=notice.high_ms).contains(&delay),
                "seed {seed}: {delay} is not in {notice:?}"
            );
            match row.class {
                Class::Arrived => assert!(delay <= 10_000, "seed {seed}"),
                Class::Late => assert!(delay > 10_000, "seed {seed}"),
                other => assert_eq!(other, Class::Uncertain),
            }
            *classes.entry(row.class).or_insert(0) += 1;
        }
    }
    assert_eq!(classes.len(), 3, "{classes:?}");
}

/// Beyond the second that is assumed, a wrong clock of a satellite can flatter
/// a delay only by as much as its fastest question of the day took to the hub.
#[test]
fn a_wrong_clock_of_a_host_never_makes_a_late_notice_arrive() {
    let mut arrived = 0;
    for seed in 0..600 {
        let mut dice = Dice::new(seed + 90_000);
        let off = i64::try_from(dice.below(60_000)).unwrap() - 30_000;
        let mut there = Book::satellite_with_clock(off);
        let mut hub = Book::hub();
        let mut truth = Vec::new();
        let mut fastest = i64::MAX;
        for number in 1..=8_u16 {
            let at = u64::from(number) * 100_000;
            let link = 5 + dice.below(300);
            fastest = fastest.min(i64::try_from(link).unwrap());
            let delay = link + dice.below(20_000);
            there.wait(at, number);
            hub.ask(at + link, number, number, PHONE)
                .received(at + delay, number, number, PHONE);
            truth.push(i64::try_from(delay).unwrap());
        }
        let hub = in_order(hub);
        let report = compare(&[hub.as_hub(), there.as_satellite()], &Options::default());
        for (number, delay) in (1..).zip(truth) {
            if row(&report, number, PHONE).unwrap().class == Class::Arrived {
                assert!(
                    delay <= 10_000 + fastest,
                    "seed {seed}: {delay}, clock {off}"
                );
                arrived += 1;
            }
        }
    }
    assert!(arrived > 100, "{arrived}");
}
