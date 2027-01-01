use crate::store::{
    Store,
    support::{Bench, Hand, START, ok, uid},
};
use std::{fs, path::PathBuf, sync::Arc};
use yebisu_recall::model::{Event, Moment, PaintReason};

const MINUTE: u64 = 60_000;

/// Three closed segments of one terminal that goes on.
fn recorded(bench: &Bench) -> (Arc<Store>, PathBuf) {
    let store = bench.store();
    let mut hand = Hand::new(bench, &store, uid(1));
    hand.begin();
    for _ in 0..3 {
        hand.print("words\r\n");
        bench.pass(11 * MINUTE);
        store.tick();
    }
    let folder = store.root().terminal(uid(1));
    (store, folder)
}

fn problems(bench: &Bench, words: &[&str]) {
    let found = bench.problems();
    for word in words {
        let named = found.iter().any(|problem| problem.contains(word));
        assert!(named, "no word on `{word}` in {found:?}");
    }
    assert_eq!(found.is_empty(), words.is_empty(), "{found:?}");
}

#[test]
fn whatever_happens_to_a_file_is_found() {
    let bench = Bench::new();
    let (_store, folder) = recorded(&bench);
    problems(&bench, &[]);
    let whole = bench.picture();
    let segment = |index: u32| folder.join(format!("{index}.seg"));

    ok(fs::remove_file(segment(1)));
    problems(&bench, &["segments 1 to 1 are missing"]);
    bench.restore(&whole);

    ok(fs::remove_file(segment(2)));
    problems(&bench, &["segments 2 to 2 are missing"]);
    bench.restore(&whole);

    ok(fs::copy(segment(0), segment(1)));
    problems(&bench, &["segment 1: "]);
    bench.restore(&whole);

    let mut bytes = ok(fs::read(segment(1)));
    bytes[100] ^= 1;
    ok(fs::write(segment(1), bytes));
    problems(&bench, &["segment 1: "]);
    bench.restore(&whole);

    ok(fs::write(folder.join("meta"), "nothing"));
    problems(&bench, &["does not read"]);
    bench.restore(&whole);
    problems(&bench, &[]);
}

#[test]
fn a_time_without_a_recorder_that_nobody_declares_is_found() {
    let bench = Bench::new();
    let store = bench.store();
    Hand::new(&bench, &store, uid(1)).begin();
    store.stop(bench.pass(MINUTE));
    drop(store);
    bench.pass(MINUTE);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    // A capture that says nothing about it.
    ok(hand.sink.known(uid(1)));
    ok(hand.give(Event::Paint {
        reason: PaintReason::AttachedAgain,
        bytes: Vec::new(),
    }));
    bench.pass(5_000);
    store.beat();
    problems(&bench, &["were not recorded"]);
}

/// The journal has the times of the clock, and the recording its own once that clock
/// was set back: one gap says both, whether moments stood still or went on.
#[test]
fn a_gap_is_found_when_the_clock_was_ahead() {
    for slower in [2, u64::MAX] {
        let bench = Bench::new();
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        hand.begin();
        hand.print("one\r\n");
        bench.pass(40_000);
        store.beat();
        bench.set_clock(START + 61 * MINUTE);
        hand.print("an hour too late\r\n");
        bench.pass(25_000);
        store.settle_all();
        bench.set_clock(START + MINUTE + 25_010);
        hand.ahead = 60 * MINUTE;
        ok(hand.give(Event::Clock(bench.now())));
        // Its time goes at a part of the pace.
        let pass = |hand: &mut Hand<'_>, ms| {
            bench.pass(ms);
            hand.ahead -= ms - ms / slower;
        };
        pass(&mut hand, 4_000);
        hand.print("two\r\n");
        pass(&mut hand, 30_000);
        store.settle_all();
        let ahead = hand.ahead;
        drop((hand, store));
        bench.pass(MINUTE);
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        hand.ahead = ahead - MINUTE;
        hand.begin();
        pass(&mut hand, 5_000);
        hand.print("three\r\n");
        bench.pass(20_000);
        store.beat();
        problems(&bench, &[]);
    }
}

#[test]
fn a_terminal_that_ended_before_needs_no_gap() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.end();
    store.stop(bench.pass(MINUTE));
    drop((hand, store));
    bench.pass(60 * MINUTE);
    let store = bench.store();
    bench.pass(60 * MINUTE);
    store.beat();
    problems(&bench, &[]);
    assert_eq!(bench.check()[0].state, "ended");
    assert_ne!(bench.check()[0].from, Moment(0));
}

/// Nothing in the folder can say that the folder is gone, so the list does, and
/// after the next start the journal.
#[test]
fn what_vanished_is_found_before_and_after_a_start() {
    let bench = Bench::new();
    let (store, folder) = recorded(&bench);
    let span = (Moment(1), Moment(2));
    let id = ok(store.texts().put(span, Vec::new(), b"text", Vec::new()));
    store.stop(bench.now());
    drop(store);
    ok(fs::remove_dir_all(&folder));
    let text = bench.path().join("text").join(format!("1-2-{id}.idx"));
    ok(fs::remove_file(text));
    problems(&bench, &["3 segments of it are listed", "index file"]);
    let before = summary(&bench);
    assert_eq!((before.problems, before.found_before), (2, 0));
    bench.pass(MINUTE);
    let store = bench.store();
    assert_eq!(ok(bench.reader().listing()).files().count(), 0);
    let after = summary(&bench);
    assert_eq!((after.problems, after.found_before), (0, 4));
    drop(store);
    // It is said once.
    let _store = bench.store();
    assert_eq!(summary(&bench).found_before, 4);
}

fn summary(bench: &Bench) -> super::Summary {
    ok(super::verify(&mut bench.reader(), &mut |_| {}))
}
