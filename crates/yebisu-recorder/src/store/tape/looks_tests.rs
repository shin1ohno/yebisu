//! Gaps between looks at a screen, put together.

use crate::{
    night::Night,
    store::support::{Bench, Hand, ok, uid},
};
use std::fs;
use yebisu_recall::{
    model::{Event, Gap, GapCause, Moment, PaintReason},
    segment::Segment,
};

const MINUTE: u64 = 60_000;

fn screens(from: Moment, to: Moment) -> Gap {
    Gap {
        cause: GapCause::ScreensOnly,
        from,
        to,
        lines: None,
    }
}

/// Looks every 250 ms for so long, each with a screen of its own. Returns when the
/// first and the last one was.
fn look(bench: &Bench, hand: &mut Hand<'_>, store: &crate::store::Store, ms: u64) -> Gap {
    let first = bench.now();
    let mut last = first;
    for n in 0..ms / 250 {
        let now = bench.pass(250);
        ok(hand.give(Event::Gap(screens(last, now))));
        ok(hand.give(Event::Paint {
            reason: PaintReason::AttachedAgain,
            bytes: format!("look {n} at {now:?}").into_bytes(),
        }));
        hand.sink.heard(hand.uid, now);
        last = now;
        if n % 4 == 0 {
            store.tick();
        }
    }
    screens(first, last)
}

/// The screens in a segment, and the gaps in it.
fn content(segment: &Segment) -> (Vec<Moment>, Vec<Gap>) {
    let (mut drawn, mut gaps) = (Vec::new(), Vec::new());
    for entry in segment.entries().filter_map(|entry| ok(entry).known()) {
        match entry.event {
            Event::Paint { bytes, .. } if bytes.starts_with(b"look") => drawn.push(entry.at),
            Event::Gap(gap) => gaps.push(gap),
            _ => {}
        }
    }
    (drawn, gaps)
}

#[test]
fn a_stretch_of_looks_is_one_loss_and_every_segment_tells_its_own() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let whole = look(&bench, &mut hand, &store, 25 * MINUTE);
    hand.print("joined\r\n");
    bench.pass(20_000);
    store.tick();
    store.beat();
    let segments = bench.segments(uid(1));
    assert_eq!(segments.len(), 3);
    for segment in &segments {
        let (drawn, gaps) = content(segment);
        assert!(drawn.len() > 1000, "every look is kept: {}", drawn.len());
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        let covered = |at: &Moment| gaps[0].from <= *at && *at <= gaps[0].to;
        assert!(drawn.iter().all(covered), "{gaps:?}");
    }
    assert_eq!(Gap::joined(bench.gaps(uid(1))), [whole]);
    let journal = ok(bench.reader().journal());
    let losses = crate::journal::losses(&journal, Moment(0));
    assert_eq!(losses.count(), 3);
    assert_eq!(bench.problems(), [""; 0]);
}

/// Who asks while it goes on hears of one stretch, up to now, and its cause.
#[test]
fn everybody_is_told_of_one_stretch_while_it_goes_on() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let whole = look(&bench, &mut hand, &store, 25 * MINUTE);
    bench.pass(11_000);
    store.beat();
    bench.pass(1_000);
    store.tick();
    let mut night = ok(Night::open(bench.reader(), bench.now()));
    let gaps = ok(night.gaps(uid(1), Moment(0), bench.now()));
    assert_eq!(gaps, [screens(whole.from, bench.now())]);
    // The status takes them from the journal.
    let journal = ok(bench.reader().journal());
    let losses = crate::control::losses(&journal, bench.now());
    assert_eq!(losses, [("screens_only".to_owned(), 1)].into());
}

#[test]
fn the_gap_stands_before_what_is_recorded_whole_again() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let whole = look(&bench, &mut hand, &store, 5_000);
    hand.print("joined\r\n");
    store.settle_all();
    let entries = bench.entries(uid(1));
    let gap = entries
        .iter()
        .position(|entry| entry.event == Event::Gap(whole));
    let output = entries
        .iter()
        .position(|entry| matches!(&entry.event, Event::Output(_)));
    assert!(gap.is_some() && gap < output, "{gap:?} {output:?}");
}

#[test]
fn a_pause_of_the_program_ends_the_gap() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let first = look(&bench, &mut hand, &store, 5_000);
    // Nobody wrote to it for a minute, by the word of the capture.
    for _ in 0..60 {
        hand.sink.heard(uid(1), bench.pass(1_000));
        store.tick();
    }
    store.beat();
    assert_eq!(bench.gaps(uid(1)), [first], "said while it goes on");
    let second = look(&bench, &mut hand, &store, 5_000);
    store.settle_all();
    assert_eq!(bench.gaps(uid(1)), [first, second]);
}

/// A recorder that is killed between two looks has recorded screens that no gap
/// speaks of yet.
#[test]
fn the_next_recorder_says_what_was_only_looked_at() {
    for forgets in [false, true] {
        let bench = Bench::new();
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        hand.begin();
        hand.print("before\r\n");
        hand.sink.heard(uid(1), bench.now());
        bench.pass(20_000);
        store.beat();
        bench.pass(10_000);
        store.tick();
        let said = look(&bench, &mut hand, &store, 60_000);
        // The masks let go of the last ones, and the disk has them.
        bench.pass(11_000);
        store.beat();
        let picture = bench.picture();
        drop((hand, store));
        bench.restore(&picture);
        assert_eq!(bench.gaps(uid(1)), []);
        if forgets {
            ok(fs::remove_file(bench.path().join("heard")));
        }
        bench.pass(5_000);
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        let known = hand.begin().unwrap_or_default();
        assert_eq!(known.at, said.to);
        // Killed again before it has recorded anything: nothing is forgotten.
        let picture = bench.picture();
        drop((hand, store));
        bench.restore(&picture);
        bench.pass(5_000);
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        assert_eq!(hand.begin().unwrap_or_default().at, said.to);
        let down = Gap {
            cause: GapCause::RecorderDown,
            from: said.to,
            to: bench.now(),
            lines: None,
        };
        hand.print("after\r\n");
        hand.sink.heard(uid(1), bench.now());
        bench.pass(20_000);
        store.beat();
        store.tick();
        store.settle_all();
        let mut gaps = bench.gaps(uid(1));
        gaps.sort_by_key(|gap| gap.from);
        assert_eq!(gaps, [said, down]);
        // From now on nothing is open any more.
        bench.pass(MINUTE);
        store.beat();
        store.tick();
        drop((hand, store));
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        let known = hand.begin().unwrap_or_default();
        assert!(known.at > said.to, "{:?} {said:?}", known.at);
        assert_eq!(bench.problems(), [""; 0]);
    }
}

#[test]
fn a_full_disk_does_not_take_the_gap_away() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(20_000);
    store.tick();
    let from = look(&bench, &mut hand, &store, 20_000).from;
    bench.disk.fill(0);
    let to = look(&bench, &mut hand, &store, 20_000).to;
    hand.print("joined\r\n");
    bench.pass(20_000);
    store.tick();
    bench.disk.free();
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    bench.pass(20_000);
    store.tick();
    hand.print("more\r\n");
    store.settle_all();
    let gaps = bench.gaps(uid(1));
    let gaps_of = gaps.iter().filter(|gap| gap.cause == GapCause::ScreensOnly);
    let whole = screens(from, to);
    assert_eq!(Gap::joined(gaps_of.copied().collect()), [whole]);
}
