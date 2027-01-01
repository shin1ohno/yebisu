use crate::{
    Error,
    journal::Fact,
    store::{
        Cover, Store, live, lock,
        support::{Bench, Hand, Words, kill_after, merge, ok, some, uid},
    },
};
use std::{fs, path::PathBuf, sync::Arc};
use yebisu_recall::{
    model::{Moment, TerminalUid},
    sync::{Change, FileName, Tell},
};

const MINUTE: u64 = 60_000;
const DAY: u64 = 86_400_000;

/// Three terminals that ended, with their text in one index file.
fn three(bench: &Bench) -> (Arc<Store>, u64) {
    let store = bench.store_with(Words::default());
    for terminal in 1..=3 {
        let mut hand = Hand::new(bench, &store, uid(terminal));
        hand.begin();
        hand.print("words\r\n");
        hand.end();
    }
    assert_eq!(ok(store.feed_text(10)), 3);
    assert_eq!(ok(store.feed_text(10)), 0);
    let merged = merge(&store);
    assert_eq!(ok(store.texts().list()).len(), 1);
    (store, merged)
}

/// Whether an index file still holds text of the terminal.
fn has_text(store: &Store, of: u8) -> bool {
    let texts = ok(store.texts().list());
    let mut texts = texts.iter();
    texts.any(|info| ok(store.texts().read(info.id)).contains(&of))
}

/// What an iPad hears that knew everything up to `cursor`.
fn news(bench: &Bench, cursor: u64) -> Vec<Change> {
    match ok(bench.reader().listing()).after(Some(cursor)) {
        Tell::Changes { changes, .. } => changes,
        other => panic!("another answer: {other:?}"),
    }
}

fn cursor(bench: &Bench) -> u64 {
    ok(bench.reader().listing()).next_number() - 1
}

fn folders(bench: &Bench) -> usize {
    ok(fs::read_dir(bench.path().join("terminals"))).count()
}

#[test]
fn forgetting_destroys_the_key_the_files_and_the_text() {
    let bench = Bench::new();
    let (store, merged) = three(&bench);

    let folder = store.root().terminal(uid(2));
    let key = ok(fs::read(folder.join("key")));
    let file = ok(fs::read(folder.join("0.seg")));
    assert!(ok(store.forget(uid(2))));
    assert!(!folder.exists());
    assert!(!bench.is_readable(&key) && !bench.is_readable(&file[60..]));
    let texts = ok(store.texts().list());
    assert_eq!(texts.len(), 1);
    assert_ne!(texts[0].id, merged);
    assert_eq!(
        ok(store.texts().read(texts[0].id)),
        [[1; 9], [3; 9]].concat()
    );
    assert!(texts[0].covers.iter().all(|cover| cover.uid != uid(2)));

    // Again, and after a restart.
    assert!(!ok(store.forget(uid(2))));
    assert!(store.forget(uid(9)).is_err());
    let forgotten = |line: &crate::journal::Line| line.fact == Fact::Forgotten { uid: uid(2) };
    assert_eq!(
        ok(store.journal())
            .iter()
            .filter(|line| forgotten(line))
            .count(),
        1
    );
    drop(store);
    bench.pass(1_000);
    let store = bench.store();
    assert!(!ok(store.forget(uid(2))));
    let known = some(ok(Hand::new(&bench, &store, uid(2)).sink.known(uid(2))));
    assert!(known.ended);
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_terminal_that_goes_on_is_not_recorded_after_it_was_forgotten() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("words\r\n");
    bench.pass(3_000);
    store.beat();
    ok(store.forget(uid(1)));
    for _ in 0..3 {
        hand.print("more words\r\n");
        bench.pass(3_000);
        store.beat();
        store.tick();
    }
    hand.end();
    assert!(!store.root().terminal(uid(1)).exists());
    assert!(store.open_terminals().is_empty());
    assert_eq!(ok(fs::read_dir(bench.path().join("terminals"))).count(), 0);
    // Not by another core's thread either.
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.print("again\r\n");
    bench.pass(3_000);
    store.beat();
    assert_eq!(ok(fs::read_dir(bench.path().join("terminals"))).count(), 0);
}

/// A crash at any step of forgetting leaves nothing that can be read, and the
/// next start does the rest.
#[test]
fn a_forgetting_that_was_interrupted_is_finished() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.end();
    drop((hand, store));
    let folder = bench.path().join("terminals").join(uid(1).to_string());
    let whole = bench.picture();
    type Step = fn(&std::path::Path);
    let steps: [Step; 2] = [
        // The key is overwritten, but still has its name.
        |folder| ok(fs::write(folder.join("key"), [0; 102])),
        |folder| ok(fs::remove_file(folder.join("key"))),
    ];
    for step in steps {
        bench.restore(&whole);
        step(&folder);
        let store = bench.store();
        assert!(!folder.exists());
        assert!(crate::journal::forgotten(&ok(store.journal())).contains(&uid(1)));
        let Tell::Changes { changes, .. } = store.cx.catalog().listing().after(Some(1)) else {
            panic!("another answer");
        };
        assert_eq!(changes, [Change::Forgotten(uid(1))]);
        assert!(!ok(store.forget(uid(1))));
    }
}

/// Killed before every change of a file, and in the middle of every write, it is
/// not begun or finished by the next start.
#[test]
fn a_forgetting_that_is_killed_anywhere_is_finished_by_the_next_start() {
    let bench = Bench::new();
    let (store, _) = three(&bench);
    let cursor = cursor(&bench);
    drop(store);
    let whole = bench.picture();
    let mut begun = 0;
    for steps in 0.. {
        bench.restore(&whole);
        let store = bench.store_with(Words::default());
        let done = kill_after(steps, || drop(store.forget(uid(2))));
        drop(store);
        bench.pass(MINUTE);
        let store = bench.store_with(Words::default());
        let known = lock(&store.forgotten).contains(&uid(2));
        begun += u32::from(known);
        if known {
            assert_eq!(folders(&bench), 2, "after {steps}");
            assert!(!has_text(&store, 2), "after {steps}");
            assert!(has_text(&store, 1) && has_text(&store, 3), "after {steps}");
            let news = news(&bench, cursor);
            assert!(news.contains(&Change::Forgotten(uid(2))), "after {steps}");
            assert!(!ok(store.forget(uid(2))));
        } else {
            assert_eq!(bench.output(uid(2)), "words\r\n", "after {steps}");
        }
        assert_eq!(bench.problems(), [""; 0], "after {steps}");
        if done {
            break;
        }
    }
    assert!(begun > 15, "{begun}");
}

/// Files are put together while one of their terminals is forgotten, and the
/// recorder is killed before it takes the new file away again. The next start finds
/// that file, in no list and with everything in it, beside whatever else is left.
#[test]
fn a_file_that_was_put_together_meanwhile_is_cleaned_by_the_next_start() {
    let bench = Bench::new();
    let store = bench.store_with(Words::default());
    for terminal in 1..=3 {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        hand.print("words\r\n");
        hand.end();
    }
    assert_eq!(ok(store.feed_text(10)), 3);
    let cursor = cursor(&bench);
    let whole = bench.picture();
    let merged = merge(&store);
    drop(store);
    let is_it = |(path, _): &(PathBuf, Vec<u8>)| {
        let name = path.to_string_lossy();
        name.ends_with(&format!("-{merged}.idx"))
    };
    let stray = some(bench.picture().into_iter().find(is_it));
    for steps in 0.. {
        bench.restore(&whole);
        let store = bench.store_with(Words::default());
        let done = kill_after(steps, || drop(store.forget(uid(2))));
        drop(store);
        let known = ok(bench.reader().journal())
            .iter()
            .any(|line| matches!(&line.fact, Fact::Forgotten { uid: of } if *of == uid(2)));
        ok(fs::write(&stray.0, &stray.1));
        bench.pass(MINUTE);
        if known {
            let store = bench.stopped();
            store.set_text_sink(Box::new(Words::default()));
            ok(store.begin("test"));
            ok(store.compare());
            assert!(!has_text(&store, 2), "after {steps}");
            assert!(has_text(&store, 1) && has_text(&store, 3), "after {steps}");
            let texts = ok(store.texts().list());
            let mut covers: Vec<u8> = texts
                .iter()
                .flat_map(|info| info.covers.iter().map(|cover| cover.uid.0[0]))
                .collect();
            covers.sort_unstable();
            assert_eq!(covers, [1, 3], "after {steps}");
            let listed: Vec<u64> = store.listed(|file| match file.name {
                FileName::Index { id } => Some(id),
                FileName::Segment { .. } => None,
            });
            assert!(texts.iter().all(|info| listed.contains(&info.id)));
            assert_eq!(listed.len(), texts.len(), "after {steps}");
            assert!(news(&bench, cursor).contains(&Change::Forgotten(uid(2))));
            assert_eq!(bench.problems(), [""; 0], "after {steps}");
        }
        if done {
            break;
        }
    }
}

#[test]
fn a_forgetting_on_a_full_disk_is_finished_once_there_is_room() {
    let bench = Bench::new();
    let (store, _) = three(&bench);
    let cursor = cursor(&bench);
    bench.disk.fill(0);
    assert!(store.forget(uid(2)).is_err());
    assert!(store.finish_forgetting().is_err());
    // What matters most needs no room.
    assert!(some_key(&bench, 2).is_none());
    assert_eq!(bench.output(uid(1)), "words\r\n");
    bench.disk.free();
    ok(store.finish_forgetting());
    assert!(!has_text(&store, 2) && has_text(&store, 1));
    assert!(news(&bench, cursor).contains(&Change::Forgotten(uid(2))));
    assert!(!ok(store.forget(uid(2))));
    assert_eq!(folders(&bench), 2);
}

fn some_key(bench: &Bench, of: u8) -> Option<Vec<u8>> {
    let folder = bench.path().join("terminals").join(uid(of).to_string());
    fs::read(folder.join("key")).ok()
}

/// The command ends with its process, and with it whatever only waits in memory.
#[test]
fn a_full_disk_does_not_bring_a_forgotten_terminal_back() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("words\r\n");
    store.stop(bench.pass(3_000));
    drop((hand, store));
    let store = bench.stopped();
    bench.disk.fill(0);
    assert!(store.forget(uid(1)).is_err());
    store.settle_all();
    drop(store);
    bench.disk.free();
    bench.pass(MINUTE);
    let store = bench.store();
    let known = some(ok(Hand::new(&bench, &store, uid(1)).sink.known(uid(1))));
    assert!(known.ended);
    assert_eq!(folders(&bench), 0);
    let journal = ok(store.journal());
    assert!(crate::journal::forgotten(&journal).contains(&uid(1)));
}

/// Two at once: a file that names both can be rewritten for neither alone.
#[test]
fn two_terminals_in_one_file_are_forgotten_after_an_error() {
    let bench = Bench::new();
    let (store, _) = three(&bench);
    bench.disk.fill(0);
    assert!(store.forget(uid(2)).is_err());
    assert!(store.forget(uid(3)).is_err());
    bench.disk.free();
    ok(store.finish_forgetting());
    assert!(!has_text(&store, 2) && !has_text(&store, 3) && has_text(&store, 1));
}

#[test]
fn text_that_comes_too_late_is_not_stored() {
    let bench = Bench::new();
    let (store, _) = three(&bench);
    ok(store.forget(uid(2)));
    let covers = [1, 2].map(|of| Cover {
        segments: Some((0, 0)),
        ..Cover::new(uid(of))
    });
    let late = store
        .texts()
        .put((Moment(1), Moment(2)), covers.into(), &[1, 2], Vec::new());
    assert!(matches!(late, Err(Error::NoSuchTerminal)), "{late:?}");
    assert!(!has_text(&store, 2));
}

/// A recording whose key was damaged can still be read by somebody who sets it
/// right, so it is forgotten like the others.
#[test]
fn what_was_put_aside_is_forgotten_too() {
    let bench = Bench::new();
    let store = bench.store();
    for terminal in [1, 2] {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        hand.print("words\r\n");
        bench.pass(3_000);
        store.beat();
    }
    drop(store);
    for terminal in [1, 2] {
        let folder = bench.path().join("terminals");
        let key = folder.join(uid(terminal).to_string()).join("key");
        let mut bytes = ok(fs::read(&key));
        let last = bytes.len() - 3;
        bytes[last] ^= 4;
        ok(fs::write(&key, bytes));
    }
    bench.pass(MINUTE);
    let store = bench.store();
    // One goes on, and is recorded anew.
    Hand::new(&bench, &store, uid(1)).begin();
    bench.pass(3_000);
    store.beat();
    assert_eq!(folders(&bench), 3);
    let problems = bench.problems();
    let asides = problems.iter().filter(|text| text.contains("aside"));
    assert_eq!(asides.count(), 2, "{problems:?}");
    // By the start of its identity, as a person names it.
    assert_eq!(ok(bench.reader().find("0202")), uid(2));
    assert!(ok(store.forget(uid(1))) && ok(store.forget(uid(2))));
    assert_eq!(folders(&bench), 0);
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn only_one_line_still_names_a_forgotten_terminal() {
    let bench = Bench::new();
    let store = bench.store();
    for terminal in [1, 2] {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        hand.print("words\r\n");
        bench.pass(11 * MINUTE);
        store.tick();
        ok(store.pause(uid(terminal)));
        ok(store.resume(uid(terminal)));
        ok(hand.give(yebisu_recall::model::Event::Gap(
            yebisu_recall::model::Gap {
                cause: yebisu_recall::model::GapCause::LinkLost,
                from: bench.now(),
                to: bench.now(),
                lines: None,
            },
        )));
        hand.end();
    }
    let lines = |of: TerminalUid| {
        ["changes", "journal"].map(|name| {
            let text = ok(fs::read_to_string(bench.path().join(name)));
            let of = of.to_string();
            text.lines().filter(|line| line.contains(&of)).count()
        })
    };
    let (before, last) = (lines(uid(2)), cursor(&bench));
    assert!(lines(uid(1)).iter().all(|count| *count >= 2));
    ok(store.forget(uid(1)));
    assert_eq!(lines(uid(1)), [1, 1]);
    assert_eq!(lines(uid(2)), before);
    // The numbers go on, so no iPad starts over.
    assert_eq!(news(&bench, last), [Change::Forgotten(uid(1))]);
    assert_eq!(news(&bench, 0), news(&bench, 1));
    drop(store);
    let store = bench.store();
    assert_eq!(lines(uid(1)), [1, 1]);
    assert!(!live::path(&store.root().terminal(uid(1))).exists());
    bench.pass(DAY);
}
