use super::*;
use crate::test_support::{Tape, typed};

fn schedule(tape: &Tape, net: &str, app: &str, receipts: bool) -> Schedule {
    let profile = Profile::parse(net).unwrap_or_else(|error| panic!("{error}"));
    let app = App::parse(app).unwrap_or_else(|error| panic!("{error}"));
    Schedule::new(&tape.session(), &profile, &app, receipts)
}

fn steps(schedule: &Schedule) -> Vec<(u64, Step)> {
    schedule
        .steps
        .iter()
        .map(|(time, step)| ((time - ORIGIN) / 1000, *step))
        .collect()
}

#[test]
fn only_the_clients_clock_moves() {
    let schedule = schedule(&typed("a"), "rtt100", "new", true);
    assert_eq!(
        steps(&schedule),
        [
            (50, Step::Frame(1)),
            (950, Step::Key(0)),
            // The question left right after the key.
            (1050, Step::Received(1)),
            (1052, Step::Frame(2)),
        ]
    );
}

#[test]
fn one_receipt_is_under_way_at_a_time() {
    let schedule = schedule(&typed("abcde"), "rtt400", "new", true);
    let received: Vec<_> = steps(&schedule)
        .into_iter()
        .filter(|(_, step)| matches!(step, Step::Received(_)))
        .collect();
    assert_eq!(
        received,
        [
            (1200, Step::Received(1)),
            (1600, Step::Received(3)),
            (2000, Step::Received(5))
        ]
    );
    let without = self::schedule(&typed("abcde"), "rtt400", "new", false);
    assert!(
        !without
            .steps
            .iter()
            .any(|(_, step)| matches!(step, Step::Received(_)))
    );
}

#[test]
fn time_never_goes_back_and_every_key_stays() {
    let tape = typed("the quick brown fox");
    for net in ["rtt50", "rtt400-lossy", "rtt200-stall"] {
        for app in ["new", "old", "3,5"] {
            let schedule = schedule(&tape, net, app, true);
            assert!(schedule.steps.is_sorted_by_key(|(time, _)| *time));
            assert!(schedule.press.is_sorted() && schedule.sent.is_sorted());
            let keys: Vec<_> = schedule
                .steps
                .iter()
                .filter_map(|(_, step)| match step {
                    Step::Key(index) => Some(*index),
                    _ => None,
                })
                .collect();
            assert_eq!(keys, (0..19).collect::<Vec<_>>());
            assert!(
                schedule
                    .press
                    .iter()
                    .zip(&schedule.sent)
                    .all(|(press, sent)| press <= sent)
            );
        }
    }
}

#[test]
fn what_arrives_together_is_one_frame() {
    // A late packet holds back two later screens: only the last is drawn.
    let mut downs = Downs {
        steps: Vec::new(),
        last: 0,
    };
    downs.push(900, Step::Frame(1));
    downs.push(700, Step::Received(4));
    downs.push(800, Step::Frame(2));
    downs.push(901, Step::Frame(3));
    assert_eq!(
        downs.steps,
        [
            (900, Step::Received(4)),
            (900, Step::Frame(2)),
            (901, Step::Frame(3))
        ]
    );
}

#[test]
fn a_recorded_uplink_delay_is_part_of_the_answer() {
    let mut tape = typed("a");
    tape.0.header.uplink = Some("rtt100-lossy".to_owned());
    if let Some(crate::recording::Entry::Input { note, .. }) = tape.0.entries.get_mut(1) {
        note.press -= 300_000;
    }
    let schedule = schedule(&tape, "rtt100", "new", false);
    assert_eq!(steps(&schedule)[1], (650, Step::Key(0)));
}
