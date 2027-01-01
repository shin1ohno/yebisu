use crate::{
    config::Config,
    journal::{Expired, Fact},
    store::{
        Cover, Store,
        support::{Bench, Hand, Words, kill_after, ok, some, uid},
    },
};
use std::{fs, sync::Arc};
use yebisu_recall::{
    model::Moment,
    sync::{Change, FileName, Tell},
};

const MINUTE: u64 = 60_000;
const DAY: u64 = 86_400_000;

fn settings(replay_days: u32, max_gb: f64) -> Config {
    Config {
        replay_days,
        text_days: 60,
        max_gb,
        ..Config::default()
    }
}

/// One terminal that ends and one that does not, with a segment each day.
fn days(bench: &Bench, store: &Arc<Store>, count: u32) {
    let mut open = Hand::new(bench, store, uid(1));
    open.begin();
    for day in 0..count {
        open.print(&format!("day {day}\r\n"));
        let mut short = Hand::new(bench, store, uid(100 + day as u8));
        short.begin();
        short.end();
        bench.pass(DAY);
        store.tick();
        let span = (Moment(bench.now().0 - DAY), bench.now());
        let cover = Cover {
            segments: Some((day, day)),
            ..Cover::new(uid(1))
        };
        ok(store.texts().put(span, vec![cover], &[7; 1000], Vec::new()));
    }
}

fn segments(bench: &Bench, of: u8) -> Option<Vec<u32>> {
    ok(bench.reader().terminal(uid(of))).map(|terminal| terminal.segments)
}

fn expired(store: &Store) -> Vec<(Expired, u64, bool)> {
    let journal = ok(store.journal()).into_iter();
    let lines = journal.filter_map(|line| match line.fact {
        Fact::Expired {
            what, files, full, ..
        } => Some((what, files, full)),
        _ => None,
    });
    lines.collect()
}

#[test]
fn replay_goes_after_its_days_and_text_after_its_own() {
    let bench = Bench::new();
    let store = bench.store();
    days(&bench, &store, 10);
    assert_eq!(segments(&bench, 1), Some((0..10).collect()));
    ok(store.keep(&settings(4, 50.0)));
    // The one that began four days ago ended moments later: it goes.
    assert_eq!(segments(&bench, 1), Some((7..10).collect()));
    assert_eq!(segments(&bench, 100), None);
    assert_eq!(segments(&bench, 109), Some(vec![0]));
    assert_eq!(ok(store.texts().list()).len(), 10);
    assert_eq!(expired(&store), [(Expired::Replay, 14, false)]);
    assert_eq!(bench.problems(), [""; 0]);
    // The iPad hears of each file that went.
    let Tell::Changes { changes, .. } = ok(bench.reader().listing()).after(Some(1)) else {
        panic!("another answer");
    };
    let gone = changes
        .iter()
        .filter(|change| matches!(change, Change::Gone(_)));
    assert_eq!(gone.count(), 14);

    bench.pass(55 * DAY);
    ok(store.keep(&settings(4, 50.0)));
    // The terminal still shows what its newest segment holds.
    assert_eq!(segments(&bench, 1), Some(vec![9]));
    assert_eq!(ok(store.texts().list()).len(), 5);
    assert_eq!(bench.problems(), [""; 0]);
    let count = expired(&store).len();
    ok(store.keep(&settings(4, 50.0)));
    assert_eq!(expired(&store).len(), count);
}

#[test]
fn the_oldest_replay_goes_first_when_there_is_no_room() {
    let bench = Bench::new();
    let store = bench.store();
    days(&bench, &store, 10);
    let all = store.stored_bytes();
    assert_eq!(all, 30 * 4096);
    let mut config = settings(30, 0.0);
    config.max_gb = (all - 5 * 4096) as f64 / 1e9;
    ok(store.keep(&config));
    assert_eq!(store.stored_bytes(), all - 5 * 4096);
    assert_eq!(ok(store.texts().list()).len(), 10);
    assert_eq!(segments(&bench, 1).map(|left| left[0]), Some(2));
    // With no replay left to remove, the oldest text goes.
    config.max_gb = 5.0 * 4096.0 / 1e9;
    ok(store.keep(&config));
    assert_eq!(segments(&bench, 1), Some(vec![9]));
    let texts = ok(store.texts().list());
    assert_eq!(texts.len(), 4);
    assert_eq!(some(texts.last()).to, bench.now());
    assert!(expired(&store).iter().all(|(_, _, full)| *full));
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_file_that_was_merged_goes_even_after_a_crash() {
    let bench = Bench::new();
    let store = bench.store();
    let span = (Moment(1), Moment(2));
    let first = ok(store.texts().put(span, Vec::new(), b"one", Vec::new()));
    let before = bench.picture();
    let second = ok(store
        .texts()
        .put(span, Vec::new(), b"one and two", vec![first]));
    // The crash came before the first file was removed or anything was listed.
    let texts = |path: &std::path::Path| path.extension().is_some_and(|kind| kind == "idx");
    let new: Vec<_> = bench
        .picture()
        .into_iter()
        .filter(|(path, _)| texts(path))
        .collect();
    drop(store);
    bench.restore(&[before, new].concat());
    let store = bench.store();
    let left: Vec<u64> = ok(store.texts().list())
        .iter()
        .map(|info| info.id)
        .collect();
    assert_eq!(left, [second]);
    let mut listed = Vec::new();
    listed.extend(
        ok(bench.reader().listing())
            .files()
            .map(|file| file.name.clone()),
    );
    assert_eq!(listed, [FileName::Index { id: second }]);
    let mut reader = bench.reader();
    let part = ok(reader.read(&FileName::Index { id: second }, 4, 3));
    assert_eq!(part.as_deref(), Some(&b"and"[..]));
}

/// Terminals that ended, with a segment for each of some days.
fn ended(bench: &Bench, store: &Arc<Store>, terminals: &[u8], count: u32) {
    let mut hands: Vec<Hand<'_>> = terminals
        .iter()
        .map(|of| Hand::new(bench, store, uid(*of)))
        .collect();
    hands.iter_mut().for_each(|hand| drop(hand.begin()));
    for day in 0..count {
        for hand in &mut hands {
            hand.print(&format!("day {day}\r\n"));
        }
        bench.pass(DAY);
        store.tick();
    }
    hands.iter_mut().for_each(Hand::end);
    store.tick();
}

fn left(bench: &Bench, terminals: &[u8]) -> Vec<usize> {
    let left = |of: &u8| {
        let folder = bench.path().join("terminals").join(uid(*of).to_string());
        crate::store::meta::segments(&folder).map_or(0, |found| found.len())
    };
    terminals.iter().map(left).collect()
}

/// The limits hold for a terminal whose record or key is damaged too.
#[test]
fn one_damaged_terminal_keeps_none_from_going() {
    for name in ["meta", "key"] {
        let bench = Bench::new();
        let store = bench.store();
        ended(&bench, &store, &[1, 2, 3], 3);
        let path = store.root().terminal(uid(2)).join(name);
        let mut bytes = ok(fs::read(&path));
        let last = bytes.len() - 5;
        bytes[last] ^= 1;
        ok(fs::write(&path, bytes));
        assert_eq!(left(&bench, &[1, 2, 3]), [4, 4, 4]);
        // The first two of each are older than three days now, the third is not.
        bench.pass(2 * DAY - MINUTE);
        ok(store.keep(&settings(3, 50.0)));
        assert_eq!(left(&bench, &[1, 2, 3]), [2, 2, 2], "{name}");
        assert_eq!(expired(&store), [(Expired::Replay, 6, false)]);
        ok(store.keep(&settings(3, 1e-6)));
        assert_eq!(left(&bench, &[1, 2, 3]), [0, 0, 0], "{name}");
        assert_eq!(store.stored_bytes(), 0);
        let journal = ok(store.journal());
        let damaged = |line: &&crate::journal::Line| matches!(line.fact, Fact::Damaged { .. });
        assert_eq!(journal.iter().filter(damaged).count(), 1);
        assert_eq!(bench.problems(), [""; 0]);
    }
}

#[test]
fn a_clock_that_is_far_ahead_removes_nothing() {
    let bench = Bench::new();
    let store = bench.store();
    ended(&bench, &store, &[1, 2], 3);
    let span = (Moment(1), bench.now());
    ok(store.texts().put(span, Vec::new(), b"text", Vec::new()));
    let config = settings(30, 50.0);
    let right = bench.now().0;
    let all = |store: &Store| (left(&bench, &[1, 2]), ok(store.texts().list()).len());
    let whole = (vec![4, 4], 1);
    bench.set_clock(right + 700 * DAY);
    ok(store.keep(&config));
    assert_eq!(all(&store), whole);
    // At the next start it is wrong again.
    store.beat();
    drop(store);
    let store = bench.store();
    bench.pass(DAY / 2);
    ok(store.keep(&config));
    assert_eq!(all(&store), whole);
    // It is set right, and nothing was lost.
    bench.set_clock(right + DAY / 2);
    ok(store.keep(&config));
    assert_eq!(all(&store), whole);
    let doubts = |line: &&crate::journal::Line| {
        matches!(line.fact, Fact::ClockDoubted { .. } | Fact::ClockTrusted)
    };
    assert_eq!(ok(store.journal()).iter().filter(doubts).count(), 2);
    // A host that was off for two years goes on after a day.
    bench.set_clock(right + 700 * DAY);
    ok(store.keep(&config));
    for _ in 0..24 {
        assert_eq!(all(&store), whole);
        bench.pass(DAY / 24);
        ok(store.keep(&config));
    }
    assert_eq!(all(&store), (vec![0, 0], 0));
}

/// The size limit cannot wait for the clock.
#[test]
fn there_is_room_with_a_doubted_clock_too() {
    let bench = Bench::new();
    let store = bench.store();
    ended(&bench, &store, &[1], 3);
    bench.set_clock(bench.now().0 + 700 * DAY);
    let mut config = settings(30, 50.0);
    config.max_gb = 2.0 * 4096.0 / 1e9;
    ok(store.keep(&config));
    assert_eq!(left(&bench, &[1]), [2]);
}

#[test]
fn one_segment_that_the_index_refuses_stops_no_other() {
    let bench = Bench::new();
    let store = bench.store_with(Words {
        refuses: Some((uid(2), 0)),
    });
    ended(&bench, &store, &[1, 2, 3, 4], 0);
    assert!(store.feed_text(16).is_err());
    assert_eq!(ok(store.texts().list()).len(), 3);
    // It is asked again, but not all the time.
    assert_eq!(ok(store.feed_text(16)), 0);
    bench.pass(61_000);
    assert!(store.feed_text(16).is_err());
    bench.pass(61_000);
    assert_eq!(ok(store.feed_text(16)), 0);
    bench.pass(61_000);
    assert!(store.feed_text(16).is_err());

    // Its replay waits for its text, as long as text is kept at all.
    bench.pass(31 * DAY);
    store.beat();
    ok(store.keep(&settings(30, 50.0)));
    assert_eq!(left(&bench, &[1, 2, 3, 4]), [0, 1, 0, 0]);
    let store = {
        drop(store);
        bench.store_with(Words::default())
    };
    assert_eq!(ok(store.feed_text(16)), 1);
    ok(store.keep(&settings(30, 50.0)));
    assert_eq!(left(&bench, &[2]), [0]);
    assert_eq!(ok(store.texts().list()).len(), 4);
}

/// Segments go in the order of their numbers, so one that waits for its text keeps
/// those after it.
#[test]
fn a_segment_that_waits_does_not_go_with_a_later_one() {
    let bench = Bench::new();
    let store = bench.store_with(Words {
        refuses: Some((uid(2), 1)),
    });
    ended(&bench, &store, &[1, 2], 3);
    assert!(store.feed_text(16).is_err());
    bench.pass(31 * DAY);
    store.beat();
    ok(store.keep(&settings(30, 50.0)));
    assert_eq!(left(&bench, &[1, 2]), [0, 3]);
    assert_eq!(expired(&store), [(Expired::Replay, 5, false)]);
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn text_that_no_index_took_is_lost_aloud() {
    let bench = Bench::new();
    let store = bench.store_with(Words {
        refuses: Some((uid(2), 0)),
    });
    ended(&bench, &store, &[1, 2], 0);
    assert!(store.feed_text(16).is_err());
    let unread = |store: &Store| -> Vec<(u64, u64)> {
        let journal = ok(store.journal()).into_iter();
        let lines = journal.filter_map(|line| match line.fact {
            Fact::Expired { files, unread, .. } => Some((files, unread)),
            _ => None,
        });
        lines.collect()
    };
    // There is room for the index file and nothing else.
    let mut config = settings(30, 50.0);
    config.max_gb = 4096.0 / 1e9;
    ok(store.keep(&config));
    assert_eq!(left(&bench, &[1, 2]), [0, 0]);
    assert_eq!(unread(&store), [(2, 1)]);
}

#[test]
fn what_was_put_aside_takes_room_and_goes_in_its_time() {
    let bench = Bench::new();
    let store = bench.store();
    ended(&bench, &store, &[1, 2], 1);
    drop(store);
    let damage = || {
        let path = bench.path().join("terminals").join(uid(2).to_string());
        ok(fs::write(path.join("key"), [7; 102]));
    };
    let whole = bench.picture();
    let config = settings(30, 50.0);
    for full in [false, true] {
        bench.restore(&whole);
        damage();
        let store = bench.store();
        assert!(
            some(Some(ok(Hand::new(&bench, &store, uid(2))
                .sink
                .known(uid(2)))))
            .is_none()
        );
        let asides = || crate::store::aside::all(store.root()).map_or(0, |found| found.len());
        assert_eq!(asides(), 1);
        let listed: u64 = ok(bench.reader().listing())
            .files()
            .filter(|file| store.root().terminal(uid(1)).exists() && file.len > 0)
            .map(crate::store::keep::size)
            .sum();
        assert!(store.stored_bytes() > listed);
        ok(store.keep(&config));
        assert_eq!((asides(), left(&bench, &[1])), (1, vec![2]));
        if full {
            let mut config = config.clone();
            config.max_gb = (store.stored_bytes() - 1) as f64 / 1e9;
            ok(store.keep(&config));
            // Before anything that can be read.
            assert_eq!((asides(), left(&bench, &[1])), (0, vec![2]));
        } else {
            bench.pass(31 * DAY);
            ok(store.keep(&config));
            assert_eq!(asides(), 0);
        }
    }
}

/// Killed before every change of a file, the next start has nothing to complain
/// about, and the next round removes the rest.
#[test]
fn an_expiry_that_is_killed_anywhere_leaves_nothing_damaged() {
    let bench = Bench::new();
    let store = bench.store_with(Words::default());
    ended(&bench, &store, &[1, 2], 1);
    ok(store.feed_text(10));
    let mut open = Hand::new(&bench, &store, uid(3));
    open.begin();
    bench.pass(DAY);
    store.tick();
    store.stop(bench.now());
    drop((open, store));
    let whole = bench.picture();
    let config = settings(30, 50.0);
    let began = bench.now().0;
    for steps in 0.. {
        bench.restore(&whole);
        bench.set_clock(began);
        let store = bench.store_with(Words::default());
        bench.pass(31 * DAY);
        store.beat();
        let done = kill_after(steps, || drop(store.keep(&config)));
        drop(store);
        bench.pass(1_000);
        let store = bench.store_with(Words::default());
        ok(store.keep(&config));
        let mut problems = bench.problems();
        // Nobody follows the open one in this test.
        problems.retain(|problem| !problem.contains("were not recorded"));
        assert_eq!(problems, [""; 0], "after {steps}");
        assert_eq!(left(&bench, &[1, 2, 3]), [0, 0, 1], "after {steps}");
        let folders = ok(fs::read_dir(bench.path().join("terminals"))).count();
        assert_eq!(folders, 1, "after {steps}");
        let journal = ok(store.journal());
        let lost = |fact: &Fact| {
            matches!(
                fact,
                Fact::Damaged { .. } | Fact::DamagedText { .. } | Fact::Forgotten { .. }
            )
        };
        assert!(
            !journal.iter().any(|line| lost(&line.fact)),
            "after {steps}"
        );
        assert_eq!(ok(store.texts().list()).len(), 4);
        if done {
            assert!(steps > 20, "{steps}");
            break;
        }
    }
}
