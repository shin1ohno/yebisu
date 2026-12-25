use crate::{
    config::Config,
    journal::{Expired, Fact},
    store::{
        Cover, Store, TextSink, Texts,
        support::{Bench, Hand, ok, some, uid},
    },
};
use std::{fs, sync::Arc};
use yebisu_recall::{
    model::{Moment, TerminalUid},
    segment::Segment,
    sync::{Change, FileName, Tell},
};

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
            uid: uid(1),
            segments: Some((day, day)),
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

/// Keeps text by terminal, one byte of identity before each piece.
struct Words;

impl TextSink for Words {
    fn closed(&mut self, segment: &Segment, texts: &Texts<'_>) -> crate::Result<()> {
        let head = segment.head();
        let cover = Cover {
            uid: head.uid,
            segments: Some((head.index, head.index)),
        };
        texts.put(
            (head.first.at, head.last.at),
            vec![cover],
            &[head.uid.0[0]; 9],
            Vec::new(),
        )?;
        Ok(())
    }

    fn without(&mut self, uid: TerminalUid, content: &[u8]) -> crate::Result<Option<Vec<u8>>> {
        let rest: Vec<u8> = content
            .iter()
            .copied()
            .filter(|byte| *byte != uid.0[0])
            .collect();
        Ok((!rest.is_empty()).then_some(rest))
    }
}

#[test]
fn forgetting_destroys_the_key_the_files_and_the_text() {
    let bench = Bench::new();
    let store = bench.store();
    store.set_text_sink(Box::new(Words));
    for terminal in 1..=3 {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        hand.print("words\r\n");
        hand.end();
    }
    assert_eq!(ok(store.feed_text(10)), 3);
    assert_eq!(ok(store.feed_text(10)), 0);
    // Merged, as an index does.
    let texts = ok(store.texts().list());
    let covers = texts.iter().flat_map(|info| info.covers.clone()).collect();
    let content: Vec<u8> = texts
        .iter()
        .flat_map(|info| ok(store.texts().read(info.id)))
        .collect();
    let ids = texts.iter().map(|info| info.id).collect();
    let merged = ok(store
        .texts()
        .put((Moment(1), Moment(2)), covers, &content, ids));
    assert_eq!(ok(store.texts().list()).len(), 1);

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
