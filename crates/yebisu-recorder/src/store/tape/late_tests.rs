//! A clock that was days ahead, and a start of the recorder after it was set right.

use crate::store::support::{Bench, Hand, START, some, uid};
use yebisu_recall::model::{Event, GapCause, Moment};

const HOUR: u64 = 60 * 60 * 1000;

/// The moments of everything printed that begins with `word`.
fn moments(bench: &Bench, hand: &Hand<'_>, word: &str) -> Vec<Moment> {
    let entries = bench.entries(hand.uid).into_iter();
    let printed = entries.filter(|entry| match &entry.event {
        Event::Output(bytes) => String::from_utf8_lossy(bytes).starts_with(word),
        _ => false,
    });
    printed.map(|entry| entry.at).collect()
}

#[test]
fn a_recording_days_ahead_goes_on_at_half_the_pace() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.set_clock(START + 72 * HOUR);
    hand.print("early\r\n");
    bench.pass(20_000);
    store.beat();
    store.settle_all();
    let last = some(bench.entries(uid(1)).last().cloned()).at;
    assert!(last > Moment(START + 72 * HOUR));
    drop((hand, store));
    bench.set_clock(START + HOUR);

    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let mut other = Hand::new(&bench, &store, uid(2));
    hand.begin();
    other.begin();
    for _ in 0..60 {
        hand.print("late\r\n");
        other.print("late\r\n");
        bench.pass(990);
        store.tick();
    }
    bench.pass(20_000);
    store.beat();
    let late = moments(&bench, &hand, "late");
    assert_eq!(late.len(), 60);
    assert!(late.is_sorted_by(|one, next| one < next), "{late:?}");
    let length = late[59].since(late[0]);
    assert!((29_000..31_000).contains(&length), "{length}");
    assert!(late[0] >= last && late[0].since(last) < 1_000);
    // The time of another terminal is that of the clock.
    let right = moments(&bench, &other, "late");
    assert!(right[0] >= Moment(START + HOUR) && right[59] < Moment(START + 2 * HOUR));
    // What the start cost is said in the moments of the recording.
    let entries = bench.entries(uid(1)).into_iter();
    let gaps: Vec<_> = entries
        .filter_map(|entry| match entry.event {
            Event::Gap(gap) if gap.cause == GapCause::RecorderDown => Some(gap),
            _ => None,
        })
        .collect();
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0].from <= gaps[0].to, "{gaps:?}");
    assert!(last.since(gaps[0].from) < 30_000 && gaps[0].to.since(last) < 1_000);
    let entries = bench.entries(uid(1)).into_iter();
    let clocks = entries.filter_map(|entry| match entry.event {
        Event::Clock(wall) => Some((wall, entry.at)),
        _ => None,
    });
    let clocks: Vec<_> = clocks.collect();
    assert!(
        matches!(clocks[..], [(wall, at)] if wall.since(Moment(START + HOUR)) < 1_000
            && at >= gaps[0].to && at <= late[0]),
        "{clocks:?}"
    );
    assert_eq!(bench.problems(), [""; 0]);

    // Once the clock has caught up, its time counts.
    bench.set_clock(START + 400 * HOUR);
    hand.print("now\r\n");
    bench.pass(20_000);
    store.beat();
    let now = moments(&bench, &hand, "now");
    assert!(now[0].since(Moment(START + 400 * HOUR)) < 1_000, "{now:?}");
}

/// A pause has its length there, too.
#[test]
fn a_recording_days_ahead_is_paused_in_its_own_time() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.set_clock(START + 72 * HOUR);
    hand.print("early\r\n");
    bench.pass(20_000);
    store.settle_all();
    drop((hand, store));
    bench.set_clock(START);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(20_000);
    store.tick();
    assert!(store.pause(uid(1)).is_ok());
    bench.pass(100_000);
    assert!(store.resume(uid(1)).is_ok());
    hand.print("late\r\n");
    bench.pass(20_000);
    store.beat();
    let entries = bench.entries(uid(1)).into_iter();
    let paused = entries.filter_map(|entry| match entry.event {
        Event::Gap(gap) if gap.cause == GapCause::Paused => Some(gap.to.since(gap.from)),
        _ => None,
    });
    let paused: Vec<u64> = paused.collect();
    assert!(
        matches!(paused[..], [length] if (49_000..51_000).contains(&length)),
        "{paused:?}"
    );
    assert_eq!(bench.problems(), [""; 0]);
}
