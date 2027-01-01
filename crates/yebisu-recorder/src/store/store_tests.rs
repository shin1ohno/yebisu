use super::{
    Store, live, meta,
    support::{Bench, Hand, START, ok, record, some, uid},
};
use crate::{capture::Known, config::Exclude};
use std::{fs, os::unix::fs::MetadataExt, path::Path};
use yebisu_recall::{
    model::{Event, Foreground, Gap, GapCause, Moment, PaintReason},
    screen::Screen,
    segment::digest,
};

const MINUTE: u64 = 60_000;

fn screen(events: impl IntoIterator<Item = Event>) -> Vec<String> {
    let mut screen = Screen::new(40, 5);
    events.into_iter().for_each(|event| screen.apply(&event));
    screen.text()
}

/// Where a gap begins when nothing is known but the moment of the last event, and that
/// the terminal was made at the start.
fn before(last: Moment) -> Moment {
    Moment((last.0 - 1_000).max(START))
}

#[test]
fn what_is_given_is_read_back_masked_and_sealed() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    assert_eq!(hand.begin(), None);
    let token = format!("ghp_{}", "abcdefghijklmnopqrstuvwxyz0123456789");
    hand.print("echo こんにちは\r\n");
    hand.print(&format!("export GITHUB_TOKEN={token}\r\n"));
    bench.pass(20_000);
    store.beat();
    let output = bench.output(uid(1));
    assert!(output.contains("こんにちは") && output.contains("GITHUB_TOKEN="));
    assert!(!output.contains(&token));
    for text in [
        "こんにちは",
        "GITHUB_TOKEN",
        &token,
        "/home/somebody",
        "\"cwd\"",
    ] {
        assert!(!bench.is_readable(text.as_bytes()), "{text} is readable");
    }
    hand.end();
    assert!(!live::path(&store.root().terminal(uid(1))).exists());
    let entries = bench.entries(uid(1));
    assert!(matches!(
        some(entries.last()).event,
        Event::Ended { code: Some(0), .. }
    ));
    assert_eq!(bench.problems(), [""; 0]);
}

/// The other terminal shows a part of the value: before it and after it, at every
/// place between two looks of the store, and also when it ends at once. The value goes
/// away at once, or stays on its screen.
#[test]
fn a_value_of_one_terminal_is_known_in_all_before_they_are_stored() {
    let token = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    const CLEAR: &str = "\x1b[2J\x1b[H";
    let mut round = 0;
    let bench = Bench::new();
    let store = bench.store();
    for lag in [-500_i64, -400, -100, 0, 50, 100, 300] {
        for begins in (0..250).step_by(50) {
            for (ends, rest) in [(false, CLEAR), (true, CLEAR), (false, ""), (true, "")] {
                if ends && lag < 0 {
                    continue;
                }
                round += 2;
                // Values that were seen in an earlier round would be known.
                let token: String = token
                    .char_indices()
                    .map(|(at, c)| {
                        if at > 8 && at % 9 == round % 9 {
                            'z'
                        } else {
                            c
                        }
                    })
                    .chain(format!("{round:03}").chars())
                    .collect();
                let part = &token[14..38];
                let mut first = Hand::new(&bench, &store, uid(round as u8));
                let mut second = Hand::new(&bench, &store, uid(round as u8 + 1));
                first.begin();
                second.begin();
                let start = 2_000 + begins;
                for now in (0..8_000_i64).step_by(10) {
                    if now == start {
                        ok(first.give(Event::Output(format!("{token}\r\n{rest}$ ").into_bytes())));
                    }
                    if now == start + lag {
                        ok(second.give(Event::Output(format!("rest {part} x\r\n").into_bytes())));
                        if ends {
                            second.end();
                        }
                    }
                    if now % 250 == 0 {
                        store.tick();
                    }
                    bench.pass(10);
                }
                store.beat();
                let stored = bench.output(second.uid);
                assert!(
                    stored.contains("rest "),
                    "{lag} {begins} {ends} {rest:?}: {stored:?}"
                );
                assert!(
                    !stored.contains(part),
                    "{lag} {begins} {ends} {rest:?}: {stored:?}"
                );
            }
        }
    }
}

#[test]
fn only_the_owner_can_read_the_files() {
    fn walk(folder: &Path) {
        assert_eq!(
            ok(fs::metadata(folder)).mode() & 0o777,
            0o700,
            "{}",
            folder.display()
        );
        for entry in ok(fs::read_dir(folder)).map(ok) {
            if entry.path().is_dir() {
                walk(&entry.path());
            } else {
                assert_eq!(
                    ok(entry.metadata()).mode() & 0o777,
                    0o600,
                    "{:?}",
                    entry.path()
                );
            }
        }
    }
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.end();
    Hand::new(&bench, &store, uid(2)).begin();
    bench.pass(5_000);
    store.beat();
    walk(&bench.path());
}

#[test]
fn a_segment_ends_after_ten_minutes_and_the_next_follows_it() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    bench.pass(9 * MINUTE);
    store.tick();
    store.beat();
    assert!(
        some(ok(bench.reader().terminal(uid(1))))
            .segments
            .is_empty()
    );
    bench.pass(MINUTE);
    store.tick();
    let folder = store.root().terminal(uid(1));
    assert_eq!(ok(meta::segments(&folder)), [0]);
    assert!(!live::path(&folder).exists());
    // Nothing happens, so there is no segment.
    bench.pass(30 * MINUTE);
    store.tick();
    assert_eq!(ok(meta::segments(&folder)), [0]);
    hand.print("two\r\n");
    hand.end();
    let segments = bench.segments(uid(1));
    let heads: Vec<_> = segments.iter().map(|segment| segment.head()).collect();
    assert_eq!(heads.len(), 2);
    assert_eq!(heads[1].first, heads[0].last);
    let terminal = some(ok(bench.reader().terminal(uid(1))));
    assert_eq!(heads[1].previous, Some(digest(&ok(terminal.segment(0)))));
    assert_eq!(heads[0].previous, None);
    // The second one alone shows the end of the first.
    let second = segments[1]
        .entries()
        .map(|entry| some(ok(entry).known()).event);
    let text = screen(second.take(3));
    assert_eq!(text[0], "$ one");
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_segment_ends_after_8_mib_and_has_a_keyframe_every_512_kib() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let burst = large(64 << 10);
    for _ in 0..(10 << 20) / burst.len() {
        hand.print(&burst);
        // Lets the masker go on.
        bench.pass(2_000);
        store.tick();
    }
    hand.end();
    let segments = bench.segments(uid(1));
    assert_eq!(segments.len(), 2);
    let head = segments[0].head();
    assert!(head.raw_bytes >= 8 << 20 && head.raw_bytes < (8 << 20) + (1 << 20));
    assert_eq!(head.keys.len(), 16);
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_restart_goes_on_in_the_same_segment() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    (0..30).for_each(|line| hand.print(&format!("line {line}\r\n")));
    let last = bench.now();
    store.stop(bench.pass(5_000));
    drop((hand, store));

    let started = bench.pass(60_000);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let known = some(hand.begin());
    assert_eq!((known.last.at, known.at), (last, before(last)));
    assert_eq!((known.cols, known.rows, known.ended), (40, 5, false));
    // The history, and then the screen as it was, its last row blank.
    assert_eq!(known.tail.len(), 31);
    assert_eq!(known.tail[0], "$ line 0");
    assert_eq!(known.tail[29..], ["line 29", ""]);
    hand.print("after\r\n");
    hand.end();
    let gaps = bench.gaps(uid(1));
    assert_eq!((gaps[0].from, gaps[0].to), (before(last), started));
    assert_eq!(bench.segments(uid(1)).len(), 1);
    assert_eq!(bench.problems(), [""; 0]);
    let again = ok(Hand::new(&bench, &store, uid(1)).sink.known(uid(1)));
    assert!(some(again).ended);
}

/// Bytes that are recorded and cost an emulator next to nothing.
fn large(bytes: usize) -> String {
    format!("\x1b_{}\x1b\\", "x".repeat(bytes))
}

/// The recorder is killed at any byte of what it writes, and another one starts.
#[test]
fn a_crash_at_any_byte_costs_only_the_end() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    for line in 0..6 {
        hand.print(&format!("line {line}\r\n"));
        bench.pass(2_500);
        store.beat();
    }
    let path = live::path(&store.root().terminal(uid(1)));
    let whole = ok(fs::read(&path));
    let full = bench.output(uid(1));
    assert_eq!(full.lines().count(), 6);
    drop((hand, store));
    // It never gave a sign of life, so only the recording says when it died.
    let journal = bench.path().join("journal");
    let lines = ok(fs::read_to_string(&journal));
    let lines = lines.lines().filter(|line| !line.contains("alive"));
    ok(fs::write(
        &journal,
        lines.map(|line| format!("{line}\n")).collect::<String>(),
    ));
    let killed = bench.picture();
    let mut most = 0;
    for len in 0..=whole.len() {
        bench.restore(&killed);
        ok(fs::write(&path, &whole[..len]));
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        let known = some(hand.begin());
        assert!(!known.ended);
        hand.print("later\r\n");
        let now = bench.pass(5_000);
        store.stop(now);
        let output = bench.output(uid(1));
        let kept = some(output.strip_suffix("later\r\n"));
        assert!(full.starts_with(kept), "at {len}");
        assert!(kept.len() >= most, "at {len}: less than with fewer bytes");
        most = kept.len();
        let problems = bench.problems();
        assert!(problems.is_empty(), "at {len}: {problems:?}");
        drop((hand, store));
    }
    assert_eq!(most, full.len());
}

#[test]
fn a_crash_between_closing_and_saying_so_loses_nothing() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    bench.pass(3_000);
    store.beat();
    let folder = store.root().terminal(uid(1));
    let (before, live) = (folder.join("meta"), live::path(&folder));
    let (meta_before, live_before) = (ok(fs::read(&before)), ok(fs::read(&live)));
    bench.pass(11 * MINUTE);
    store.tick();
    let list = ok(fs::read(bench.path().join("changes")));
    assert!(!list.is_empty());
    drop((hand, store));
    // As if the crash came right after the segment got its name.
    ok(fs::write(&before, meta_before));
    ok(fs::write(&live, live_before));
    ok(fs::write(bench.path().join("changes"), ""));

    let store = bench.store();
    assert_eq!(store.cx.catalog().listing().files().count(), 1);
    let mut hand = Hand::new(&bench, &store, uid(1));
    let known = some(hand.begin());
    assert_eq!(known.tail[0], "$ one");
    hand.print("two\r\n");
    hand.end();
    assert_eq!(bench.output(uid(1)), "one\r\ntwo\r\n");
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_disk_that_is_full_for_a_while_costs_nothing() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("before\r\n");
    bench.pass(3_000);
    store.beat();
    // A few bytes fit, so half a block is left behind.
    bench.disk.fill(20);
    for line in 0..5 {
        hand.print(&format!("during {line}\r\n"));
        bench.pass(3_000);
        store.beat();
    }
    assert!(!store.is_storage_working());
    bench.disk.free();
    store.beat();
    assert!(store.is_storage_working());
    hand.print("after\r\n");
    hand.end();
    let output = bench.output(uid(1));
    assert_eq!(output.lines().count(), 7);
    let gaps = bench.gaps(uid(1));
    assert_eq!(gaps.len(), 1);
    assert_eq!(
        (gaps[0].cause, gaps[0].lines),
        (GapCause::StorageFull, Some(0))
    );
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_disk_that_stays_full_is_declared_once_it_takes_something() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("before\r\n");
    let saved = bench.now();
    bench.pass(3_000);
    store.beat();
    bench.disk.fill(0);
    let burst = large(500_000);
    let mut refused = 0;
    for _ in 0..30 {
        refused += u32::from(hand.try_print(&burst).is_err());
        bench.pass(3_000);
        store.tick();
    }
    // 8 MiB wait in memory; more is refused, not lost in silence.
    assert!(refused > 0, "nothing was refused");
    let waiting = store.cx.waiting.load(std::sync::atomic::Ordering::Relaxed);
    assert!(waiting <= 9 << 20, "{waiting} bytes wait");
    bench.disk.free();
    let now = bench.now();
    store.beat();
    let gaps = bench.gaps(uid(1));
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert_eq!(
        (gaps[0].cause, gaps[0].lines),
        (GapCause::StorageFull, None)
    );
    assert!(gaps[0].from >= saved && gaps[0].to == now);
    // Whoever gave the lost events hears of it, and then draws anew.
    if hand.try_print("x").is_err() {
        ok(hand.give(Event::Gap(gaps[0])));
    }
    ok(hand.give(Event::Paint {
        reason: PaintReason::AttachedAgain,
        bytes: b"drawn anew".to_vec(),
    }));
    hand.end();
    assert_eq!(bench.problems(), [""; 0]);
    let losses = ok(store.journal());
    let losses = crate::journal::losses(&losses, Moment(0)).count();
    assert!(losses >= 1);
}

#[test]
fn a_new_terminal_on_a_full_disk_is_kept_in_memory() {
    let bench = Bench::new();
    let store = bench.store();
    bench.disk.fill(0);
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("early\r\n");
    bench.pass(3_000);
    store.beat();
    assert!(!store.root().terminal(uid(1)).exists());
    bench.disk.free();
    store.beat();
    assert_eq!(bench.output(uid(1)), "early\r\n");
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn nothing_of_a_paused_terminal_is_kept() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("before\r\n");
    let paused = bench.now();
    ok(store.pause(uid(1)));
    ok(store.pause(uid(1)));
    for line in 0..20 {
        hand.print(&format!("private {line}\r\n"));
    }
    ok(hand.give(Event::Title("private title".to_owned())));
    // It survives a restart.
    bench.pass(20 * MINUTE);
    store.stop(bench.now());
    drop((hand, store));
    bench.pass(MINUTE);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("private as well\r\n\x1b[2J\x1b[Hshown at the end\r\n");
    let resumed = bench.pass(5_000);
    ok(store.resume(uid(1)));
    hand.print("after\r\n");
    hand.end();

    let entries = bench.entries(uid(1));
    assert!(!format!("{entries:?}").contains("private"), "{entries:?}");
    assert_eq!(bench.output(uid(1)), "before\r\nafter\r\n");
    let gaps = bench.gaps(uid(1));
    assert_eq!(gaps.len(), 1);
    assert_eq!(
        gaps[0],
        Gap {
            cause: GapCause::Paused,
            from: paused,
            to: resumed,
            lines: None
        }
    );
    let text = screen(entries.into_iter().map(|entry| entry.event));
    assert_eq!(text[..2], ["shown at the end", "after"]);
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_pause_without_a_recorder_covers_the_time_without_it() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let last = bench.now();
    store.stop(bench.pass(5_000));
    drop((hand, store));
    bench.pass(MINUTE);
    let store = bench.stopped();
    ok(store.pause(uid(1)));
    store.settle_all();
    drop(store);
    bench.pass(MINUTE);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    ok(store.resume(uid(1)));
    hand.end();
    let gaps = bench.gaps(uid(1));
    assert_eq!(
        (gaps[0].cause, gaps[0].from),
        (GapCause::Paused, before(last))
    );
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_program_in_an_excluded_directory_is_not_recorded() {
    let mut bench = Bench::new();
    bench.config.exclude = Exclude {
        directories: vec!["/home/somebody/secret".to_owned()],
        ..Exclude::default()
    };
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let at = |cwd: &str| {
        Event::Foreground(Some(Box::new(Foreground {
            name: "bash".to_owned(),
            argv: Vec::new(),
            cwd: cwd.to_owned(),
        })))
    };
    hand.print("open\r\n");
    ok(hand.give(at("/home/somebody/secret/plans")));
    assert!(store.open_terminals()[0].excluded);
    hand.print("hidden\r\n");
    bench.pass(5_000);
    store.beat();
    hand.print("\x1b[2J\x1b[H");
    ok(hand.give(at("/home/somebody")));
    hand.print("open again\r\n");
    hand.end();
    let entries = format!("{:?}", bench.entries(uid(1)));
    assert_eq!(bench.output(uid(1)), "open\r\nopen again\r\n");
    assert!(
        !entries.contains("hidden") && !entries.contains("plans"),
        "{entries}"
    );
    assert_eq!(bench.gaps(uid(1))[0].cause, GapCause::Paused);
}

#[test]
fn the_end_of_a_paused_terminal_is_recorded() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    ok(store.pause(uid(1)));
    hand.print("private\r\n");
    hand.end();
    let entries = bench.entries(uid(1));
    let last: Vec<_> = entries
        .iter()
        .rev()
        .take(3)
        .map(|entry| &entry.event)
        .collect();
    assert!(matches!(last[0], Event::Ended { .. }));
    assert!(matches!(
        last[1],
        Event::Gap(Gap {
            cause: GapCause::Paused,
            ..
        })
    ));
    assert!(matches!(last[2], Event::Paused));
    assert_eq!(bench.output(uid(1)), "");
}

#[test]
fn a_terminal_nobody_sees_again_gets_a_gap() {
    let mut bench = Bench::new();
    let store = bench.store();
    Hand::new(&bench, &store, uid(1)).begin();
    Hand::new(&bench, &store, uid(2)).begin();
    let last = bench.now();
    store.stop(bench.pass(5_000));
    drop(store);
    bench.pass(MINUTE);
    bench.booted = Some(bench.now());
    let store = bench.store();
    // Only one of them comes back.
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(9 * MINUTE);
    store.tick();
    assert_eq!(bench.gaps(uid(2)), []);
    let now = bench.pass(2 * MINUTE);
    store.tick();
    assert_eq!(
        bench.gaps(uid(2)),
        [Gap {
            cause: GapCause::HostDown,
            from: before(last),
            to: now,
            lines: None
        }]
    );
    assert_eq!(bench.gaps(uid(1)).len(), 1);
    // It is said once.
    store.stop(bench.pass(MINUTE));
    drop((hand, store));
    let store = bench.store();
    bench.pass(20 * MINUTE);
    store.tick();
    assert_eq!(bench.gaps(uid(2)).len(), 1);
    store.beat();
    assert_eq!(bench.problems().len(), 0, "{:?}", bench.check());
}

#[test]
fn a_sleep_of_the_host_is_declared_without_a_loss() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("before\r\n");
    let from = bench.now();
    let to = bench.pass(60 * MINUTE);
    store.slept(from, to);
    hand.print("after\r\n");
    hand.end();
    let gaps = bench.gaps(uid(1));
    assert_eq!(
        gaps,
        [Gap {
            cause: GapCause::HostDown,
            from,
            to,
            lines: Some(0)
        }]
    );
    assert_eq!(bench.output(uid(1)), "before\r\nafter\r\n");
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_kill_costs_what_came_after_the_last_sign_of_life_at_most() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("kept\r\n");
    let kept = bench.now();
    bench.pass(10_000);
    store.beat();
    // It waits in the masker when the recorder dies.
    hand.print("lost\r\n");
    drop((hand, store));
    bench.pass(MINUTE);
    let store = bench.store();
    let known: Known = some(Hand::new(&bench, &store, uid(1)).begin());
    assert_eq!((known.last.at, known.at), (kept, before(kept)));
    assert_eq!(bench.output(uid(1)), "kept\r\n");
}

/// After a restart facts are in memory first, long before the gap and the drawing
/// that let them be stored.
#[test]
fn the_status_says_until_when_a_recording_can_be_read() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let told = |store: &Store| store.open_terminals()[0].to;
    let read = || some(bench.entries(uid(1)).last()).at;
    hand.begin();
    hand.print("before\r\n");
    bench.pass(3_000);
    store.beat();
    assert_eq!(told(&store), read());
    drop((hand, store));
    bench.pass(MINUTE);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    let known = some(ok(hand.sink.known(uid(1))));
    ok(hand.give(Event::Title("after".to_owned())));
    bench.pass(3_000);
    store.beat();
    assert_eq!((told(&store), read()), (known.last.at, known.last.at));
    ok(hand.give(Event::Gap(Gap {
        cause: GapCause::RecorderDown,
        from: known.at,
        to: bench.now(),
        lines: None,
    })));
    let bytes = b"after\r\n".to_vec();
    let reason = PaintReason::AttachedAgain;
    ok(hand.give(Event::Paint { reason, bytes }));
    let drawn = bench.now();
    bench.pass(20_000);
    store.beat();
    assert_eq!((told(&store), read()), (drawn, drawn));
}

/// Killed again and again, each time before the drawing after the gap is safe.
#[test]
fn a_recorder_that_never_gets_far_leaves_no_hole() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("first\r\n");
    let last = bench.now();
    bench.pass(3_000);
    store.beat();
    drop((hand, store));
    for run in 0..6 {
        bench.pass(10_000);
        let store = bench.store();
        let mut hand = Hand::new(&bench, &store, uid(1));
        let known = some(ok(hand.sink.known(uid(1))));
        assert_eq!(
            (known.at, known.tail[0].as_str()),
            (before(last), "$ first")
        );
        // Facts come first, then the gap, and a drawing that waits for longer.
        let mut named = record("t1");
        named.name = Some(format!("run-{run}"));
        ok(hand.give(Event::Record(Box::new(named))));
        ok(hand.give(Event::Title(format!("run {run}"))));
        bench.pass(3_000);
        store.beat();
        if run % 2 == 0 {
            ok(hand.give(Event::Gap(Gap {
                cause: GapCause::RecorderDown,
                from: known.at,
                to: bench.now(),
                lines: Some(0),
            })));
            bench.pass(3_000);
            store.beat();
        }
        assert_eq!(bench.entries(uid(1)).len(), 5);
    }
    bench.pass(1_000);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.end();
    assert_eq!(bench.gaps(uid(1)).len(), 1);
    assert_eq!(bench.gaps(uid(1))[0].from, before(last));
    assert_eq!(bench.problems(), [""; 0]);
}

#[test]
fn a_loss_while_a_gap_is_owed_takes_the_gap_back() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("first\r\n");
    let last = bench.now();
    bench.pass(3_000);
    store.beat();
    drop((hand, store));
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    ok(hand.sink.known(uid(1)));
    ok(hand.give(Event::Size { cols: 80, rows: 20 }));
    ok(hand.give(Event::Gap(Gap {
        cause: GapCause::RecorderDown,
        from: last,
        to: bench.now(),
        lines: Some(0),
    })));
    bench.pass(3_000);
    store.tick();
    // The drawing that would have proved it is too large for any entry.
    let bytes = vec![b'x'; yebisu_recall::model::MAX_PAYLOAD + 1];
    let reason = PaintReason::AttachedAgain;
    // Refused now, or when the masker lets go of it.
    let _ = hand.give(Event::Paint { reason, bytes });
    bench.pass(3_000);
    store.tick();
    store.beat();
    let gaps = bench.gaps(uid(1));
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert_eq!((gaps[0].from, gaps[0].lines), (last, None));
    // The size was taken back too, and is said again.
    while hand.give(Event::Size { cols: 80, rows: 20 }).is_err() {}
    bench.pass(3_000);
    store.beat();
    let size = |event: &Event| matches!(event, Event::Size { cols: 80, rows: 20 });
    assert!(bench.entries(uid(1)).iter().any(|entry| size(&entry.event)));
}

#[test]
fn a_record_changes_only_when_it_does() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let mut named = record("t1");
    named.name = Some("builder".to_owned());
    for _ in 0..3 {
        ok(hand.give(Event::Record(Box::new(named.clone()))));
    }
    hand.end();
    let entries = bench.entries(uid(1));
    let records = entries
        .iter()
        .filter(|entry| matches!(entry.event, Event::Record(_)));
    assert_eq!(records.count(), 2);
    let sizes = entries
        .iter()
        .filter(|entry| matches!(entry.event, Event::Size { .. }));
    assert_eq!(sizes.count(), 1);
    assert_eq!(some(entries.first()).at, Moment(START));
}

/// The hardware clock held local time, and the network set it right after the
/// recorder had started. The capture gives every event the last moment again until
/// the clock has caught up.
#[test]
fn a_clock_that_is_set_back_holds_nothing_up() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("before\r\n");
    let last = bench.now();
    bench.pass(3_000);
    store.tick();
    let real = last.0 - 9 * 60 * MINUTE;
    bench.set_clock(real);
    ok(hand.sink.append(uid(1), last, Event::Clock(Moment(real))));
    let mut wanted = "before\r\n".to_owned();
    for minute in 0..30 {
        let line = format!("minute {minute}\r\n");
        wanted.push_str(&line);
        ok(hand
            .sink
            .append(uid(1), last, Event::Output(line.into_bytes())));
        for _ in 0..48 {
            bench.pass(250);
            store.tick();
        }
        // Within the time that the masks and a save may take.
        std::thread::sleep(std::time::Duration::from_millis(if minute == 0 {
            800
        } else {
            0
        }));
        store.beat();
        assert_eq!(bench.output(uid(1)), wanted);
        bench.pass(MINUTE - 12_000);
    }
    // Segments still end after ten minutes, and numbers and moments go on.
    assert!(bench.segments(uid(1)).len() >= 3);
    drop((hand, store));
    bench.pass(MINUTE);
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    assert_eq!(some(hand.begin()).last.at, last);
    hand.end();
    assert_eq!(bench.output(uid(1)), wanted);
    assert_eq!(bench.problems(), [""; 0]);
}

/// The masks wait by the steady clock too: a secret that comes in two parts is
/// not let go of early because the wall clock stands still.
#[test]
fn a_clock_that_stands_still_lets_nothing_go_early() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(3_000);
    store.beat();
    let at = bench.now();
    bench.set_clock(at.0 - 60 * MINUTE);
    let parts = [
        concat!("ghp", "_Zq3vK8sWn1TbYx6"),
        "LrD0mPf5HcJ7uAe2GiO9k\r\n",
    ];
    let mut give = |part: &str| {
        let event = Event::Output(part.as_bytes().to_vec());
        ok(hand.sink.append(uid(1), at, event));
    };
    give(parts[0]);
    bench.pass(1_000);
    store.beat();
    assert_eq!(bench.output(uid(1)), "");
    give(parts[1]);
    bench.pass(12_000);
    store.beat();
    assert_eq!(bench.output(uid(1)), format!("{}\r\n", "*".repeat(40)));
}

/// The masks count from when output was read. Were it from when it came to the
/// store, a busy host would have more in memory, and a kill would cost more.
#[test]
fn the_way_to_the_store_counts_as_waiting() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    bench.pass(3_000);
    store.beat();
    let mut late = |ago: u64, text: &str| {
        let at = Moment(bench.now().0 - ago);
        ok(hand
            .sink
            .append(uid(1), at, Event::Output(text.as_bytes().to_vec())));
        store.beat();
        bench.output(uid(1))
    };
    assert_eq!(late(0, "one\r\n"), "");
    bench.pass(2_000);
    assert_eq!(late(2_000, "two\r\n"), "one\r\ntwo\r\n");
    // After the clock was set forward nobody can tell how long ago it was, so it
    // waits from now on; a minute or two later all is as before.
    bench.set_clock(bench.now().0 + 30_000);
    assert_eq!(late(29_000, "three\r\n"), "one\r\ntwo\r\n");
    bench.pass(2_000);
    assert_eq!(late(0, "four\r\n"), "one\r\ntwo\r\nthree\r\n");
    for _ in 0..3 {
        bench.pass(61_000);
        late(0, "more\r\n");
    }
    bench.pass(5_000);
    assert!(late(2_000, "five\r\n").ends_with("more\r\nfive\r\n"));
}
