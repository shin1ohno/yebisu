//! Files that a crash of the host, a bad disk or a careless copy left.

use super::{
    live,
    support::{Bench, Hand, START, Words, ok, some, uid},
};
use crate::journal::{Fact, Line};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use yebisu_recall::{
    model::{Event, Gap, GapCause, Moment},
    screen::Screen,
};

const MINUTE: u64 = 60_000;

fn is_damage(line: &Line) -> bool {
    matches!(line.fact, Fact::Damaged { .. })
}

#[test]
fn a_damaged_unfinished_segment_does_not_stop_the_recorder() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    for line in 0..5 {
        hand.print(&format!("line {line}\r\n"));
        bench.pass(3_000);
        store.beat();
    }
    let path = live::path(&store.root().terminal(uid(1)));
    drop((hand, store));
    // Nothing in it can be told from noise.
    let len = ok(fs::metadata(&path)).len();
    ok(fs::write(&path, vec![1; len as usize]));
    bench.pass(MINUTE);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    assert!(hand.begin().is_some());
    hand.print("goes on\r\n");
    hand.end();
    assert_eq!(bench.output(uid(1)), "goes on\r\n");
    let journal = ok(store.journal());
    assert!(journal.iter().any(is_damage));
    assert_eq!(bench.gaps(uid(1)).len(), 1);
}

/// 60 lines on the disk, each saved alone, and the bytes of the file.
fn saved_lines(bench: &Bench) -> (PathBuf, Vec<u8>) {
    let store = bench.store();
    let mut hand = Hand::new(bench, &store, uid(1));
    hand.begin();
    for line in 0..60 {
        hand.print(&format!("line {line}\r\n"));
        bench.pass(2_500);
        store.beat();
    }
    let path = live::path(&store.root().terminal(uid(1)));
    drop((hand, store));
    bench.pass(MINUTE);
    let bytes = ok(fs::read(&path));
    (path, bytes)
}

/// What a crash of the host can leave: a page that never reached the disk.
#[test]
fn a_damaged_part_of_an_unfinished_segment_costs_itself_alone() {
    let bench = Bench::new();
    let (path, bytes) = saved_lines(&bench);
    let whole = bench.picture();
    let len = bytes.len();
    // At the start of the file, in it, and at its end.
    for (from, to) in [(100, 400), (len / 2, len / 2 + 500), (len - 300, len)] {
        bench.restore(&whole);
        let mut damaged = bytes.clone();
        damaged[from..to].fill(0);
        ok(fs::write(&path, damaged));
        // Whoever only reads gets the rest as well, and hears of it.
        let read = bench.output(uid(1));
        let kept = read.lines().count();
        assert!((50..60).contains(&kept), "{kept} lines after {from}..{to}");
        assert_eq!(bench.problems().is_empty(), to == len);

        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        assert!(some(hand.begin()).at <= bench.now());
        hand.print("later\r\n");
        hand.end();
        assert_eq!(bench.output(uid(1)), format!("{read}later\r\n"));
        // Every line that is missing is in a gap.
        let gaps = bench.gaps(uid(1));
        assert_eq!(gaps.len(), if to == len { 1 } else { 2 }, "{gaps:?}");
        for line in 0..60 {
            let at = Moment(START + 10 + line * 2_510);
            let there = read.contains(&format!("line {line}\r\n"));
            let covered = |gap: &Gap| gap.from <= at && at <= gap.to && gap.lines.is_none();
            assert!(there || gaps.iter().any(covered), "line {line}: {gaps:?}");
        }
        // After the gap the screen shows only what was drawn since.
        let events = bench.entries(uid(1)).into_iter().map(|entry| entry.event);
        let mut blank = true;
        let mut screen = Screen::new(40, 5);
        for event in events {
            screen.apply(&event);
            if matches!(event, Event::Gap(gap) if gap.cause == GapCause::Unexplained) {
                blank = false;
            } else if !blank && matches!(event, Event::Paint { .. }) {
                blank = screen.text().iter().all(String::is_empty);
            }
        }
        assert!(blank);
        let aside = |problem: &String| !problem.contains("aside");
        assert!(
            !bench.problems().iter().any(aside),
            "{:?}",
            bench.problems()
        );
        let journal = ok(store.journal());
        assert_eq!(journal.iter().any(is_damage), to != len);
    }
}

/// The recorder that writes the file finds the damage when it closes it.
#[test]
fn a_part_that_is_damaged_while_it_is_recorded_costs_itself_alone() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    for line in 0..30 {
        hand.print(&format!("line {line}\r\n"));
        bench.pass(2_500);
        store.beat();
    }
    let path = live::path(&store.root().terminal(uid(1)));
    let mut bytes = ok(fs::read(&path));
    let middle = bytes.len() / 2;
    bytes[middle..middle + 200].fill(0);
    ok(fs::write(&path, bytes));
    bench.pass(11 * MINUTE);
    store.tick();
    // The capture has to draw anew.
    assert!(hand.try_print("lost\r\n").is_err());
    hand.begin();
    hand.print("later\r\n");
    hand.end();
    let output = bench.output(uid(1));
    let kept = output.lines().count();
    assert!((26..31).contains(&kept), "{output}");
    assert!(output.contains("line 0\r\n") && output.contains("line 29\r\n"));
    assert!(output.ends_with("later\r\n"));
    let causes: Vec<GapCause> = bench.gaps(uid(1)).iter().map(|gap| gap.cause).collect();
    assert!(causes.contains(&GapCause::Unexplained), "{causes:?}");
}

/// A backup that was brought back can have opened everything to everybody.
#[test]
fn files_are_given_back_to_their_owner() {
    fn walk(folder: &Path, each: &mut dyn FnMut(&Path)) {
        each(folder);
        for path in ok(fs::read_dir(folder)).map(|entry| ok(entry).path()) {
            if path.is_dir() {
                walk(&path, each);
            } else {
                each(&path);
            }
        }
    }
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("words\r\n");
    bench.pass(11 * MINUTE);
    store.tick();
    let span = (Moment(1), Moment(2));
    ok(store.texts().put(span, Vec::new(), b"text", Vec::new()));
    drop((hand, store));
    walk(&bench.path(), &mut |path| {
        let mode = if path.is_dir() { 0o755 } else { 0o644 };
        ok(fs::set_permissions(path, fs::Permissions::from_mode(mode)));
    });
    let _store = bench.store();
    walk(&bench.path(), &mut |path| {
        let mode = ok(fs::metadata(path)).mode() & 0o777;
        let wanted = if path.is_dir() { 0o700 } else { 0o600 };
        assert_eq!(mode, wanted, "{}", path.display());
    });
}

/// Whatever is wrong with the files, what the terminals show now is recorded.
#[test]
fn a_recorder_starts_with_any_damage() {
    let bench = Bench::new();
    let store = bench.store_with(Words::default());
    for terminal in 1..=3 {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        hand.print("words\r\n");
        bench.pass(11 * MINUTE);
        store.tick();
        hand.print("more\r\n");
        bench.pass(3_000);
        store.beat();
    }
    assert!(ok(store.feed_text(10)) >= 3);
    drop(store);
    let whole = bench.picture();
    for (path, bytes) in &whole {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // Without these there is nothing to go on with, and it says so.
        if ["host.json", "key", "mask.key"].contains(&&*name)
            && path.parent() == Some(&bench.path())
        {
            continue;
        }
        for damage in [
            Vec::new(),
            vec![1; bytes.len()],
            bytes[..bytes.len() / 2].to_vec(),
        ] {
            bench.restore(&whole);
            ok(fs::write(path, damage));
            bench
                .disk
                .fill(if name == "journal" { 0 } else { i64::MAX });
            let store = bench.stopped();
            store.set_text_sink(Box::new(Words::default()));
            ok(store.begin("test"));
            let _ = store.compare();
            bench.disk.free();
            let store = std::sync::Arc::new(store);
            let mut hand = Hand::new(&bench, &store, uid(9));
            hand.begin();
            hand.print("new\r\n");
            bench.pass(3_000);
            store.beat();
            assert_eq!(bench.output(uid(9)), "new\r\n", "{name}");
        }
    }
}
