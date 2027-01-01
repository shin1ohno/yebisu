//! What a start can say of the time until when a terminal was heard: as late as
//! it was, and never later than what is still there.

use super::{super::live, *};
use crate::{
    journal::Fact,
    store::support::{Bench, Faulty, Hand, START, ok, some, uid},
};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    os::unix::fs::MetadataExt,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering},
};
use yebisu_recall::model::{Event, Gap, GapCause};

const MINUTE: u64 = 60_000;

fn claims(bench: &Bench) -> BTreeMap<TerminalUid, u64> {
    let heard = bench.reader().heard().into_iter();
    heard.map(|(uid, until)| (uid, until.0 - START)).collect()
}

/// A terminal that was heard until some time after its last output, and the
/// moment.
fn quiet(bench: &Bench, hand: &mut Hand<'_>, store: &Store) -> Moment {
    hand.begin();
    bench.pass(MINUTE);
    store.beat();
    hand.print("hello\r\n");
    let until = bench.pass(7 * MINUTE);
    hand.sink.heard(hand.uid, until);
    store.beat();
    bench.pass(EVERY);
    store.tick();
    until
}

#[test]
fn a_kill_after_minutes_of_nothing_costs_seconds() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let until = quiet(&bench, &mut hand, &store);
    // The recorder dies some seconds later, and another one comes.
    drop((hand, store));
    bench.pass(3_000);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    assert_eq!(some(hand.begin()).at, until);
    bench.pass(MINUTE);
    store.beat();
    assert_eq!(bench.gaps(uid(1))[0].from, until);
    assert_eq!(bench.problems(), [""; 0]);
    let outage = journal_outages(&store);
    assert_eq!(
        outage[0].from, until,
        "and the host was not deaf for longer"
    );
}

/// A recorder that is killed right after a terminal was made knows of no moment in
/// which that was heard. Nothing is missing from before it was made.
#[test]
fn a_gap_does_not_begin_before_the_terminal() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(200);
    hand.print("hello\r\n");
    bench.pass(300);
    store.settle_all();
    drop((hand, store));
    bench.pass(3_000);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    assert_eq!(some(hand.begin()).at, Moment(START));
}

fn journal_outages(store: &Store) -> Vec<crate::journal::Outage> {
    crate::journal::outages(&ok(store.journal()))
}

#[test]
fn a_stop_writes_down_what_was_heard_last() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    quiet(&bench, &mut hand, &store);
    hand.print("bye\r\n");
    let until = bench.pass(1_000);
    hand.sink.heard(uid(1), until);
    store.stop(bench.now());
    assert_eq!(claims(&bench), BTreeMap::from([(uid(1), until.0 - START)]));
}

#[test]
fn what_waits_for_the_masks_or_the_disk_holds_the_word_back() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let until = quiet(&bench, &mut hand, &store);
    let look = |hand: &mut Hand<'_>| {
        let now = bench.now();
        hand.sink.heard(uid(1), now);
        bench.pass(EVERY);
        store.tick();
        (now, claims(&bench)[&uid(1)] + START)
    };
    // The masks keep what may still grow for ten seconds.
    hand.print("a line that does not end");
    let printed = bench.now();
    hand.sink.heard(uid(1), printed);
    bench.pass(3_000);
    store.tick();
    store.keep_heard(true);
    assert_eq!(claims(&bench)[&uid(1)] + START, until.0);
    // A disk that is full takes neither the output nor the word.
    bench.disk.fill(0);
    hand.print("\r\nmore\r\n");
    let (_, told) = look(&mut hand);
    assert_eq!(told, until.0);
    bench.disk.free();
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    let (now, _) = look(&mut hand);
    store.beat();
    let (later, told) = look(&mut hand);
    assert!(
        told == now.0 || told == later.0,
        "{told}: {now:?} {later:?}"
    );
}

/// The store lost what it had taken: whoever asks before that is declared must not
/// hear that it was recorded.
#[test]
fn a_word_on_events_that_were_lost_is_void() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let until = quiet(&bench, &mut hand, &store);
    hand.print("this waits in the masks");
    hand.sink.heard(uid(1), bench.pass(10));
    // There is no more room for it when the masks let go of it.
    store.cx.waiting.fetch_add(1 << 30, Ordering::Relaxed);
    bench.pass(MINUTE);
    store.tick();
    store.cx.waiting.fetch_sub(1 << 30, Ordering::Relaxed);
    assert_eq!(some(ok(hand.sink.known(uid(1)))).at, until);
}

/// The gap of a restart is not on the disk before the drawing after it.
#[test]
fn nothing_is_vouched_for_while_a_gap_is_owed() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let until = quiet(&bench, &mut hand, &store);
    drop((hand, store));
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    ok(hand.sink.known(uid(1)));
    ok(hand.give(Event::Gap(Gap {
        cause: GapCause::RecorderDown,
        from: until,
        to: bench.pass(1_000),
        lines: None,
    })));
    bench.pass(MINUTE);
    hand.sink.heard(uid(1), bench.now());
    store.beat();
    store.keep_heard(true);
    assert_eq!(claims(&bench)[&uid(1)] + START, until.0);
    ok(hand.give(Event::Output(b"$ ".to_vec())));
    bench.pass(MINUTE);
    let now = bench.now();
    hand.sink.heard(uid(1), now);
    store.beat();
    store.keep_heard(true);
    assert_eq!(claims(&bench)[&uid(1)] + START, now.0);
}

#[test]
fn a_recording_that_lost_its_end_is_not_believed() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    quiet(&bench, &mut hand, &store);
    let path = live::path(&store.root().terminal(uid(1)));
    drop((hand, store));
    // As after a disk that lied about what it had written.
    let bytes = ok(fs::read(&path));
    ok(fs::write(&path, &bytes[..bytes.len() - 1]));
    let store = bench.store();
    let known = some(Hand::new(&bench, &store, uid(1)).begin());
    // What is left is from the moment in which the terminal was made.
    assert_eq!((known.at, known.last.at), (Moment(START), Moment(START)));
}

#[test]
fn a_terminal_that_ended_or_was_forgotten_is_not_in_the_file() {
    let bench = Bench::new();
    let store = bench.store();
    for number in 1..=3 {
        let mut hand = Hand::new(&bench, &store, uid(number));
        quiet(&bench, &mut hand, &store);
    }
    drop(store);
    let store = bench.store();
    assert_eq!(claims(&bench).len(), 3);
    // Not even while its core is away.
    ok(store.forget(uid(2)));
    let mut hand = Hand::new(&bench, &store, uid(3));
    hand.begin();
    hand.end();
    store.keep_heard(true);
    assert_eq!(claims(&bench).into_keys().collect::<Vec<_>>(), [uid(1)]);
    let name = uid(2).to_string();
    let said = |line: &&crate::journal::Line| format!("{line:?}").contains(&name);
    let journal = ok(store.journal());
    let left: Vec<_> = journal.iter().filter(said).collect();
    assert!(
        matches!(left[..], [line] if matches!(line.fact, Fact::Forgotten { .. })),
        "{left:?}"
    );
}

#[test]
fn verify_finds_a_gap_that_begins_later_than_was_proven() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    quiet(&bench, &mut hand, &store);
    drop((hand, store));
    let store = bench.store();
    let started = bench.now();
    bench.pass(MINUTE);
    let mut hand = Hand::new(&bench, &store, uid(1));
    ok(hand.sink.known(uid(1)));
    let late = Gap {
        cause: GapCause::RecorderDown,
        from: Moment(started.0 - 2_000),
        to: bench.now(),
        lines: None,
    };
    ok(hand.give(Event::Gap(late)));
    ok(hand.give(Event::Output(b"$ ".to_vec())));
    bench.pass(20 * MINUTE);
    store.beat();
    store.beat();
    let problems = bench.problems();
    assert!(
        problems.len() == 1 && problems[0].contains("not recorded"),
        "{problems:?}"
    );
}

/// What was printed after the clock was set back has an earlier date than the last
/// proof before that.
#[test]
fn a_clock_that_was_set_back_meanwhile_moves_the_word_back() {
    let from = |set: &dyn Fn(&Bench)| {
        let bench = Bench::new();
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        let until = quiet(&bench, &mut hand, &store);
        drop((hand, store));
        bench.pass(20_000);
        set(&bench);
        bench.pass(3_000);
        let store = bench.store();
        let known = some(Hand::new(&bench, &store, uid(1)).begin());
        until.0.cast_signed() - known.at.0.cast_signed()
    };
    let by = |ms: i64| {
        move |bench: &Bench| {
            bench.set_clock(bench.now().0.saturating_add_signed(ms));
        }
    };
    assert_eq!(from(&by(0)), 0);
    assert_eq!(from(&by(-5_000)), 5_000);
    assert_eq!(from(&by(3_600_000)), 0, "one set forward changes nothing");
}

#[test]
fn a_file_that_does_not_read_says_nothing() {
    let bench = Bench::new();
    let path = bench.path().join(NAME);
    for text in ["", "{", "[]", r#"{"version":2,"at":1,"heard":[]}"#] {
        ok(fs::write(&path, text));
        assert!(bench.reader().heard().is_empty());
        drop(bench.store());
    }
}

/// A disk that forgets what was not synced when the host crashes.
struct Forgetful {
    disk: Arc<Faulty>,
    /// How long each file was when it was synced, by its number.
    synced: Mutex<HashMap<u64, u64>>,
}

impl crate::store::Disk for Forgetful {
    fn write(&self, file: &File, bytes: &[u8]) -> io::Result<()> {
        self.disk.write(file, bytes)
    }

    fn sync(&self, file: &File) -> io::Result<()> {
        let found = file.metadata()?;
        let mut synced = self.synced.lock().unwrap_or_else(PoisonError::into_inner);
        synced.insert(found.ino(), found.len());
        Ok(())
    }
}

impl Forgetful {
    fn crash(&self, live: &Path) {
        let Ok(found) = fs::metadata(live) else {
            return;
        };
        let synced = self.synced.lock().unwrap_or_else(PoisonError::into_inner);
        let len = synced.get(&found.ino()).copied().unwrap_or(0);
        let file = ok(OpenOptions::new().write(true).open(live));
        ok(file.set_len(len.min(found.len())));
    }
}

/// Numbers that look random and are the same for the same seed.
fn roll(state: &mut u64, sides: u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*state >> 33) % sides
}

/// Output, words on it, saves, kills and crashes at random. After each restart
/// every line that came before a word that is still believed must be there.
#[test]
fn whatever_ends_the_recorder_no_word_outlives_its_output() {
    let mut believed = 0;
    for seed in 0..400 {
        let mut state = seed;
        let bench = Bench::new();
        let disk = Arc::new(Forgetful {
            disk: bench.disk.clone(),
            synced: Mutex::default(),
        });
        let start = || {
            let store = bench.stopped_on(disk.clone());
            ok(store.begin("test"));
            ok(store.compare());
            Arc::new(store)
        };
        let mut store = start();
        let mut hand = Hand::new(&bench, &store, uid(1));
        hand.begin();
        let mut lines = 0;
        // Each word, and how many lines had been given before it.
        let mut words: Vec<(Moment, u32)> = Vec::new();
        for _ in 0..200 {
            match roll(&mut state, 24).min(18) {
                0..=5 => {
                    lines += 1;
                    let end = ["\r\n", ""][usize::from(roll(&mut state, 4) == 0)];
                    hand.print(&format!("line {lines};{end}"));
                }
                6..=9 => {
                    words.push((bench.now(), lines));
                    hand.sink.heard(uid(1), bench.now());
                }
                10..=12 => drop(bench.pass(roll(&mut state, 9_000))),
                13..=16 => store.tick(),
                17 => store.beat(),
                18 if words.len() < 9 => {}
                _ => {
                    let crash = roll(&mut state, 2) == 0;
                    let live = live::path(&store.root().terminal(uid(1)));
                    drop((hand, store));
                    if crash {
                        disk.crash(&live);
                    }
                    bench.pass(1_000);
                    store = start();
                    hand = Hand::new(&bench, &store, uid(1));
                    let there =
                        |line: &u32| bench.output(uid(1)).contains(&format!("line {line};"));
                    let known = hand.begin();
                    let at = known.map_or(Moment(0), |known| known.at);
                    let word = words.iter().rev().find(|(until, _)| *until <= at);
                    if let Some((until, before)) = word {
                        believed += u32::from(*until == at);
                        let lost = (1..=*before).find(|line| !there(line));
                        assert_eq!(lost, None, "seed {seed}: {at:?} is too late");
                    }
                    break;
                }
            }
        }
    }
    println!("{believed} words were believed");
    assert!(believed > 100, "{believed}");
}
