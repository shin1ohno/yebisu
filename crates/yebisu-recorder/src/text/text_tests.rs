use super::merge::merge_all;
use crate::{
    night::Night,
    store::{
        Store,
        support::{Bench, Hand, kill_after, ok, uid},
    },
};
use yebisu_recall::{
    extract::{Extractor, Line},
    model::{Event, Moment, TerminalUid},
    report::Source,
};

const MINUTE: u64 = 60_000;
/// After it, nothing can follow a segment that belongs before.
const SETTLED: u64 = 21_000;

/// Every line of a terminal: from index files, and what is in none.
fn lines(bench: &Bench, uid: TerminalUid) -> Vec<Line> {
    let mut night = ok(Night::open(bench.reader(), bench.now()));
    ok(night.lines(uid, Moment(0), Moment(u64::MAX)))
}

/// The same from index files alone.
fn indexed(store: &Store, uid: TerminalUid) -> Vec<Line> {
    let texts = store.texts();
    let mut found = Vec::new();
    for info in ok(texts.list()) {
        let (_, index) = ok(texts.open(info.id, &super::cache(1 << 20)));
        ok(index.lines(uid, Moment(0), Moment(u64::MAX), |line| {
            found.push(line);
            std::ops::ControlFlow::Continue(())
        }));
    }
    found
}

/// What one extractor that reads the whole recording says.
fn at_once(bench: &Bench, uid: TerminalUid) -> Vec<Line> {
    let mut extractor = Extractor::new(uid);
    let mut lines = Vec::new();
    for entry in bench.entries(uid) {
        extractor.feed(&entry, &mut |line| lines.push(line));
    }
    extractor.publish(bench.now(), &mut |line| lines.push(line));
    lines
}

/// The same words at the same place are one appearance, however often they are
/// written: so they stay beside their neighbours.
fn sorted(lines: &[Line]) -> Vec<(u64, &str)> {
    let mut all: Vec<_> = lines
        .iter()
        .map(|line| (line.place.seq, line.text.as_str()))
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Nothing is missing, and nothing is there that one extractor does not say. By
/// chance a line is written also as it stood before it grew, and the last row of
/// a wrapped one once more beside the row below it.
#[track_caller]
fn assert_same(ours: &[Line], whole: &[Line], what: &str) {
    let (ours, whole) = (sorted(ours), sorted(whole));
    let not_in = |these: &[(u64, &str)], those: &[(u64, &str)]| -> Vec<String> {
        let is_part = |line: &(u64, &str)| {
            let mut later = those.iter().filter(|one| one.0 >= line.0);
            later.any(|one| one.1.contains(line.1))
        };
        let these = these.iter().filter(|line| !those.contains(line));
        these
            .filter(|line| !is_part(line))
            .map(|line| format!("{line:?}"))
            .collect()
    };
    let (missing, extra) = (not_in(&whole, &ours), not_in(&ours, &whole));
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{what}: missing {missing:?}, extra {extra:?}"
    );
}

/// Prints like a person's afternoon: rows, a status line that is drawn again and
/// again, wrapped paragraphs, and pauses of any length.
fn afternoon(store: &Store, hand: &mut Hand<'_>, seed: u64, steps: u32, mut each: impl FnMut()) {
    let mut dice = seed;
    let mut roll = |sides: u64| {
        dice = dice
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (dice >> 33) % sides
    };
    for step in 0..steps {
        let name = format!("{seed}.{step}");
        match roll(10) {
            0..=4 => hand.print(&format!("row {name} is unique\r\n")),
            5 => hand.print(&format!(
                "a paragraph {name} that is longer than the forty columns of this window\r\n"
            )),
            6 => hand.print(&format!("\rworking {}%\x1b[K", roll(100))),
            7 => hand.print(&format!("\x1b[2J\x1b[Hcleared for {name}\r\n")),
            8 => hand.print(&format!("grows {name}")),
            _ => hand.print(" and goes on\r\n"),
        }
        let pause = match roll(20) {
            0 => 11 * MINUTE,
            1..=3 => 40_000,
            4..=9 => 1_500,
            _ => 30,
        };
        hand.bench.pass(pause);
        store.tick();
        each();
    }
}

#[test]
fn text_that_comes_in_segments_is_that_of_the_whole_recording() {
    for seed in 1..=12 {
        let bench = Bench::new();
        let store = bench.indexed();
        let mut hand = Hand::new(&bench, &store, uid(1));
        hand.begin();
        afternoon(&store, &mut hand, seed, 160, || {
            ok(store.feed_text(100));
        });
        let whole = at_once(&bench, uid(1));
        let ours = lines(&bench, uid(1));
        assert!(ok(store.texts().list()).len() > 3, "several files");
        assert!(whole.len() > 100, "{}", whole.len());
        assert_same(&ours, &whole, &format!("seed {seed}"));
        merge_all(&store);
        let merged = lines(&bench, uid(1));
        assert_same(&merged, &whole, &format!("merged, seed {seed}"));
    }
}

/// What is read once more of a long segment begins at a keyframe in the middle of it,
/// and that does not say how wide the screen is.
#[test]
fn a_full_screen_keeps_its_rows_over_a_border() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    ok(hand.give(Event::Size { cols: 120, rows: 5 }));
    hand.print("\x1b[?1049h");
    let colours = "\x1b[1m\x1b[22m".repeat(80);
    for turn in 0..900 {
        let row = |row: u32| {
            let words = format!("row {row} of the turn {} is long enough", turn / 60);
            format!("\x1b[{row};1H{colours}{words:.<110}")
        };
        hand.print(&(1..=5).map(row).collect::<String>());
        bench.pass(1_000);
        store.tick();
    }
    bench.pass(SETTLED);
    store.beat();
    ok(store.feed_text(100));
    assert_eq!(bench.segments(uid(1)).len(), 2);
    let ours = lines(&bench, uid(1));
    assert_same(&ours, &at_once(&bench, uid(1)), "a full screen");
    assert_eq!(ours.len(), 75, "{ours:#?}");
}

/// An iPad gets index files alone, so the last words of a program that waits for
/// its owner have to be in one.
#[test]
fn the_last_words_before_a_long_silence_are_in_a_file() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("Which of the two shall I take?");
    bench.pass(10 * MINUTE);
    store.tick();
    // The masks, the disk and the clock of the segment.
    bench.pass(MINUTE);
    store.tick();
    assert_eq!(ok(store.feed_text(100)), 1);
    let has_it = |lines: &[Line]| {
        let lines = sorted(lines).into_iter();
        lines
            .filter(|(_, text)| text.contains("shall I take"))
            .count()
    };
    assert_eq!(has_it(&indexed(&store, uid(1))), 1);
    // It goes on after an hour, and nothing is written twice.
    bench.pass(60 * MINUTE);
    hand.print("\r\nthe first\r\n");
    hand.end();
    bench.pass(SETTLED);
    store.tick();
    ok(store.feed_text(100));
    let lines = indexed(&store, uid(1));
    assert_eq!(has_it(&lines), 1, "{lines:?}");
    assert!(
        lines.iter().any(|line| line.text == "the first"),
        "{lines:?}"
    );
}

/// A segment that was closed a moment ago may be followed by what the masks still
/// hold, so it has to wait.
#[test]
fn a_segment_that_was_just_closed_waits() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    bench.pass(10 * MINUTE);
    hand.print("two\r\n");
    bench.pass(12_000);
    store.tick();
    assert_eq!(bench.segments(uid(1)).len(), 1);
    assert_eq!(ok(store.feed_text(100)), 0);
    bench.pass(SETTLED);
    assert_eq!(ok(store.feed_text(100)), 1);
    assert_eq!(ok(store.feed_text(100)), 0);
    // Nothing can follow the end of a program.
    hand.print("three\r\n");
    hand.end();
    store.tick();
    assert_eq!(ok(store.feed_text(100)), 1);
}

/// Killed before any change of a file: work is done again, lines are not.
#[test]
fn a_kill_costs_work_and_no_line() {
    let make = |bench: &Bench| {
        let store = bench.indexed();
        let mut hand = Hand::new(bench, &store, uid(1));
        hand.begin();
        afternoon(&store, &mut hand, 3, 90, || {});
        hand.end();
        bench.pass(SETTLED);
        store.tick();
    };
    let bench = Bench::new();
    make(&bench);
    let before = bench.picture();
    let whole = at_once(&bench, uid(1));
    let mut kills = 0;
    for steps in 0.. {
        bench.restore(&before);
        let done = {
            let store = bench.indexed();
            kill_after(steps, || {
                ok(store.feed_text(100));
                merge_all(&store);
            })
        };
        let store = bench.indexed();
        ok(store.feed_text(100));
        merge_all(&store);
        let ours = indexed(&store, uid(1));
        assert_same(&ours, &whole, &format!("killed at {steps}"));
        if done {
            break;
        }
        kills += 1;
    }
    assert!(kills > 20, "{kills}");
}

#[test]
fn a_forgotten_terminal_leaves_the_text_of_the_others() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hands = [1, 2, 3].map(|of| Hand::new(&bench, &store, uid(of)));
    for hand in &mut hands {
        hand.begin();
        hand.print(&format!("words of terminal {}\r\n", hand.uid.0[0]));
        hand.end();
    }
    bench.pass(SETTLED);
    store.tick();
    assert_eq!(ok(store.feed_text(100)), 3);
    merge_all(&store);
    assert_eq!(ok(store.texts().list()).len(), 1);
    assert!(ok(store.forget(uid(2))));
    let texts = |of| indexed(&store, uid(of)).len();
    assert_eq!((texts(1), texts(2), texts(3)), (texts(3), 0, texts(1)));
    assert!(texts(1) > 0);
    let covers = ok(store.texts().list()).remove(0).covers;
    let covers: Vec<_> = covers.into_iter().map(|cover| cover.uid).collect();
    assert_eq!(covers, [uid(1), uid(3)]);
    drop(store);
    assert_eq!(bench.problems(), Vec::<String>::new());
}

/// The recording of a day long ago went, and its text says whose it was.
#[test]
fn text_knows_its_terminal() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let mut record = crate::store::support::record("t1");
    record.name = Some("planner".to_owned());
    record.argv = vec!["claude".to_owned(), "x".repeat(10_000)];
    ok(hand.give(Event::Record(Box::new(record))));
    hand.print("one\r\n");
    hand.end();
    bench.pass(SETTLED);
    store.tick();
    ok(store.feed_text(100));
    let cover = ok(store.texts().list()).remove(0).covers.remove(0);
    let record = cover.record.unwrap_or_default();
    assert_eq!(record.name.as_deref(), Some("planner"));
    assert_eq!(record.argv, ["claude"]);
}

/// Real nights: text by segments against one extractor that reads them all.
#[test]
#[ignore = "wants a copy of a recorder's folder in YEBISU_RECORDER_COPY"]
fn a_real_night_in_segments_is_that_of_the_whole() {
    use crate::store::{reader::Reader, root::Root};
    let folder = std::env::var_os("YEBISU_RECORDER_COPY").unwrap_or_default();
    let reader = Reader::new(ok(Root::open(std::path::Path::new(&folder))));
    let (mut all, mut gone, mut more) = (0, 0, 0);
    let mut took = [std::time::Duration::ZERO; 2];
    for terminal in ok(reader.terminals()).0 {
        if terminal.segments.len() < 2 {
            continue;
        }
        let start = std::time::Instant::now();
        let mut whole = Vec::new();
        let mut extractor = Extractor::new(terminal.uid);
        let mut last = Moment(0);
        for index in &terminal.segments {
            let segment = ok(terminal.decoded(*index));
            last = segment.head().last.at;
            for entry in segment.entries() {
                if let Some(entry) = ok(entry).known() {
                    extractor.feed(&entry, &mut |line| whole.push(line));
                }
            }
        }
        extractor.publish(last, &mut |line| whole.push(line));
        took[0] += start.elapsed();
        let start = std::time::Instant::now();
        let mut ours = Vec::new();
        for index in &terminal.segments {
            let read = |index| Ok(terminal.decoded(index).ok());
            let mut lines = ok(super::lines::Lines::from(terminal.uid, *index, None, read));
            lines.read(&ok(terminal.decoded(*index)), &mut |line| ours.push(line));
            lines.close(None, &mut |line| ours.push(line));
        }
        took[1] += start.elapsed();
        let words = |lines: &[Line]| {
            let mut words: std::collections::HashMap<String, i64> = Default::default();
            for (_, text) in sorted(lines) {
                // As search sees it, and whichever sign a spinner shows.
                let mut folded = String::new();
                yebisu_recall::normal::fold(text, &mut folded);
                let folded = folded.trim_start_matches('*').to_owned();
                *words.entry(folded).or_default() += 1;
            }
            words
        };
        let (a, b) = (words(&whole), words(&ours));
        let lost = a.iter().filter(|(text, _)| !b.contains_key(*text)).count();
        let extra: i64 = b
            .iter()
            .map(|(text, count)| (count - a.get(text).unwrap_or(&0)).max(0))
            .sum();
        println!(
            "{} segments, {} lines, {lost} texts missing, {extra} lines more",
            terminal.segments.len(),
            sorted(&whole).len()
        );
        if std::env::var_os("SHOW").is_some() {
            let lost = a.keys().filter(|text| !b.contains_key(*text));
            lost.take(12).for_each(|text| println!("   - {text:?}"));
            let extra = b
                .iter()
                .filter(|(text, count)| *count > a.get(*text).unwrap_or(&0));
            extra
                .take(12)
                .for_each(|(text, count)| println!("   + {count} {text:?}"));
        }
        all += sorted(&whole).len();
        gone += lost;
        more += extra;
    }
    println!("all: {all} lines, {gone} missing, {more} more; {took:?}");
}
