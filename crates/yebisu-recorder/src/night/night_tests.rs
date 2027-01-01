use super::Night;
use crate::{
    store::support::{Bench, Hand, START, ok, record, some, uid},
    text::{merge::merge_all, search::search},
};
use std::{fs, sync::Arc};
use yebisu_recall::{
    model::{Event, Foreground, Gap, GapCause, Moment, PaintReason, Record, Status, TerminalUid},
    report::{Known, Missing, Source},
};

const MINUTE: u64 = 60_000;

fn night(bench: &Bench) -> Night {
    ok(Night::open(bench.reader(), bench.now()))
}

fn status(state: &str) -> Event {
    Event::Status(Some(Box::new(Status {
        state: state.to_owned(),
        ..Status::default()
    })))
}

fn known(night: &mut Night, of: TerminalUid) -> Known {
    let mut all = night.terminals().into_iter();
    some(all.find(|known| known.uid == of))
}

/// A question that nobody has answered for two hours: since when it stands must
/// be told, although every segment since then says it again.
#[test]
fn what_holds_is_known_with_its_beginning() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    ok(hand.give(Event::Title("a plan".to_owned())));
    ok(hand.give(Event::Foreground(Some(Box::new(Foreground {
        name: "claude".to_owned(),
        ..Foreground::default()
    })))));
    ok(hand.give(status("working")));
    for _ in 0..3 {
        bench.pass(11 * MINUTE);
        hand.print("still here\r\n");
        store.tick();
    }
    let since = bench.pass(MINUTE);
    ok(hand.give(status("blocked")));
    for _ in 0..12 {
        bench.pass(11 * MINUTE);
        hand.print("a clock ticks\r\n");
        store.tick();
    }
    bench.pass(12_000);
    store.beat();
    assert!(bench.segments(uid(1)).len() > 10);
    let mut night = night(&bench);
    let known = known(&mut night, uid(1));
    let standing = ok(night.standing(&known, bench.now()));
    assert_eq!(standing.since, Some(since));
    assert_eq!(
        standing.status.map(|status| status.state).as_deref(),
        Some("blocked")
    );
    assert_eq!(standing.title, "a plan");
    assert_eq!(some(standing.foreground).name, "claude");
    let before = ok(night.standing(&known, since));
    assert_eq!(
        before.status.map(|status| status.state).as_deref(),
        Some("working")
    );
    assert_eq!(before.since, Some(Moment(START)));
    assert!(ok(night.standing(&known, Moment(5))).last.is_none());
}

/// Every segment, finished or not, gives its own entries and none twice.
#[test]
fn a_stretch_is_read_across_segments() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    for number in 0..30 {
        hand.print(&format!("line {number}\r\n"));
        bench.pass(MINUTE);
        store.tick();
    }
    bench.pass(12_000);
    store.beat();
    let all = bench.entries(uid(1));
    assert!(bench.segments(uid(1)).len() >= 3);
    let mut night = night(&bench);
    for (from, to) in [(0, all.len() - 1), (4, 9), (all.len() / 2, all.len() - 1)] {
        let (from, to) = (all[from].at, all[to].at);
        let mut found = Vec::new();
        ok(night.entries(uid(1), from, to, &mut |entry| found.push(entry.clone())));
        let wanted: Vec<_> = all
            .iter()
            .filter(|one| one.at >= from && one.at <= to)
            .cloned()
            .collect();
        assert_eq!(found, wanted);
    }
    // Every place shows its line, also at the border of two segments.
    for entry in &all {
        let Event::Output(bytes) = &entry.event else {
            continue;
        };
        let rows = some(ok(night.screen_at(uid(1), entry.at, Some(entry.seq))));
        let line = String::from_utf8_lossy(bytes).trim().to_owned();
        let is_there = rows.iter().any(|row| row.ends_with(&line));
        assert!(is_there, "{line} is not in {rows:?}");
        assert!(ok(night.screen_at(uid(1), entry.at.plus(1), None)).is_some());
    }
    let last = some(all.last());
    assert!(ok(night.screen_at(uid(1), last.at, Some(last.seq + 1))).is_none());
    assert!(ok(night.screen_at(uid(2), last.at, None)).is_none());
}

/// A pause that is not over is in no recording yet, and the report has to say it.
#[test]
fn a_paused_terminal_has_a_gap_until_now() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    let since = bench.pass(MINUTE);
    ok(store.pause(uid(1)));
    bench.pass(5 * MINUTE);
    hand.print("nobody may read this\r\n");
    store.beat();
    let gap = Gap {
        cause: GapCause::Paused,
        from: since,
        to: bench.now(),
        lines: None,
    };
    let mut night = night(&bench);
    assert_eq!(ok(night.gaps(uid(1), Moment(0), bench.now())), [gap]);
    let report = ok(night.report(Moment(0), bench.now())).0;
    let missing = report
        .missing
        .iter()
        .filter(|one| one.cause == GapCause::Paused);
    assert_eq!(missing.count(), 1, "{:?}", report.missing);
}

/// Its core is away, or no recorder runs: since when nothing is known is no secret.
#[test]
fn a_terminal_that_is_not_heard_any_more_has_a_gap_until_now() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    bench.pass(MINUTE);
    let heard = bench.now();
    hand.sink.heard(uid(1), heard);
    let gaps = || -> Vec<_> {
        let (from, to) = (Moment(0), bench.now());
        let gaps = ok(night(&bench).gaps(uid(1), from, to)).into_iter();
        gaps.map(|gap| (gap.cause, gap.from, gap.to)).collect()
    };
    bench.pass(MINUTE);
    store.beat();
    store.tick();
    assert_eq!(gaps(), [], "a minute is nothing");
    bench.pass(5 * MINUTE);
    assert_eq!(gaps(), [(GapCause::Unexplained, heard, bench.now())]);
    drop((hand, store));
    assert_eq!(gaps(), [(GapCause::RecorderDown, heard, bench.now())]);
    // It is over, and its own gap says all of it.
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.sink.heard(uid(1), bench.now());
    bench.pass(MINUTE);
    store.beat();
    store.tick();
    let over = gaps();
    assert!(over.len() == 1 && over[0].1 == heard, "{over:?}");
    hand.end();
    bench.pass(10 * MINUTE);
    assert_eq!(gaps().len(), 1, "it has ended");
}

/// Two programs that only run, and nobody has heard of them for three minutes:
/// because the recorder is gone, or because the core is. Each keeps its row, which
/// says so, whatever part of the night is asked for.
#[test]
fn a_terminal_that_is_not_heard_any_more_keeps_its_row() {
    for has_recorder in [false, true] {
        let bench = Bench::new();
        let store = bench.store();
        let mut hands = [1, 2].map(|of| Hand::new(&bench, &store, uid(of)));
        for hand in &mut hands {
            let record = Record {
                argv: ["sleep", "3600"].map(str::to_owned).to_vec(),
                cwd: "/work".to_owned(),
                cols: 40,
                rows: 5,
                ..record(&format!("t{}", hand.uid.0[0]))
            };
            ok(hand.give(Event::Record(Box::new(record))));
            ok(hand.give(Event::Size { cols: 40, rows: 5 }));
            ok(hand.give(Event::Paint {
                reason: PaintReason::Attached,
                bytes: Vec::new(),
            }));
        }
        hands[0].print("compiling the big thing\r\n");
        hands[1].print("downloading the archive\r\n");
        bench.pass(20_000);
        for hand in &mut hands {
            hand.sink.heard(hand.uid, bench.now());
        }
        bench.pass(1_000);
        store.beat();
        store.tick();
        let recorder = has_recorder.then(|| store.clone());
        drop((hands, store));
        for minutes in [3, 30] {
            bench.pass(minutes * MINUTE);
            for since in [60, 1] {
                let from = Moment(bench.now().0 - since * MINUTE);
                let report = ok(night(&bench).report(from, bench.now())).0;
                let rows = report.rows.iter();
                let rows: Vec<_> = rows
                    .map(|row| (row.uid, row.unknown_since.is_some()))
                    .collect();
                let what = format!("{has_recorder}, {minutes}, {since}: {:#?}", report.rows);
                assert_eq!((rows.len(), report.dropped), (2, 0), "{what}");
                assert!(rows.iter().all(|row| row.1), "{what}");
                assert_eq!(report.counts.unknown, 2, "{what}");
            }
        }
        drop(recorder);
    }
}

/// The clock of the host was an hour ahead until it was set right: what was recorded
/// since has moments that have not come yet. Whoever asks about everything until now
/// hears of it, and in which time nothing can be found.
#[test]
fn what_was_recorded_by_a_clock_that_was_ahead_is_told() {
    let hour = 60 * MINUTE;
    let bench = Bench::new();
    bench.set_clock(START + hour);
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let ahead = bench.pass(12_000);
    bench.set_clock(START + 12_000);
    hand.ahead = hour;
    ok(hand.give(Event::Clock(bench.now())));
    bench.pass(MINUTE);
    hand.print("test_lemon FAILED\r\n1 failed, 0 passed\r\n");
    ok(hand.give(status("blocked")));
    bench.pass(MINUTE);
    hand.print("Drop the table orders_2019? [y/N] ");
    bench.pass(12_000);
    store.beat();
    let now = bench.now();
    let mut night = night(&bench);
    let hole = Gap {
        cause: GapCause::Unexplained,
        from: Moment(START + 12_000),
        to: ahead,
        lines: None,
    };
    assert_eq!(ok(night.gaps(uid(1), Moment(0), Moment(u64::MAX))), [hole]);
    for to in [now, Moment(now.0 - 5_000), now.plus(5_000)] {
        let report = ok(night.report(Moment(START), to)).0;
        assert_eq!((report.rows.len(), report.dropped), (1, 0), "{report:#?}");
        let has_hole = |one: &&Missing| one.cause == hole.cause && one.ms >= hour / 2;
        assert!(
            report.missing.iter().any(|one| has_hole(&one)),
            "{report:#?}"
        );
    }
    for words in ["test_lemon", "orders_2019"] {
        let found = some(ok(search(&mut bench.reader(), words, 9, now)));
        assert_eq!(found.hits.len(), 1, "{words}");
    }
    // A day that is over has nothing of it.
    let earlier = ok(night.report(Moment(0), Moment(START - MINUTE))).0;
    assert_eq!(earlier.rows.len(), 0);
}

/// Text comes from index files and from what is in none, in one order.
#[test]
fn lines_are_those_of_the_time() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let mut at = Vec::new();
    for number in 10..50 {
        hand.print(&format!("line {number}\r\n"));
        at.push(bench.now());
        bench.pass(MINUTE);
        store.tick();
        ok(store.feed_text(9));
    }
    bench.pass(12_000);
    store.beat();
    assert!(ok(store.texts().list()).len() >= 2);
    let lines = ok(night(&bench).lines(uid(1), at[5], at[38]));
    let texts: Vec<_> = lines.iter().map(|line| line.text.clone()).collect();
    let mut wanted: Vec<_> = (15..=48).map(|number| format!("line {number}")).collect();
    // A line can be there twice, beside its neighbour.
    let mut found = texts.clone();
    found.dedup();
    wanted.retain(|line| !found.contains(line));
    assert!(wanted.is_empty(), "missing {wanted:?} in {texts:?}");
    assert!(!found.contains(&"line 14".to_owned()) && !found.contains(&"line 49".to_owned()));
}

/// The recorder puts files together and writes some anew while a report is made. It
/// has the same text then.
#[test]
fn files_that_are_put_together_meanwhile_take_nothing_away() {
    let bench = Bench::new();
    let store = bench.indexed();
    for of in 1..=3 {
        let mut hand = Hand::new(&bench, &store, uid(of));
        hand.begin();
        for number in 10..30 {
            hand.print(&format!("line {number} of {of}\r\n"));
            bench.pass(MINUTE);
            store.tick();
            ok(store.feed_text(9));
        }
        bench.pass(12_000);
        store.beat();
    }
    let all = |night: &mut Night, of| {
        let lines = ok(night.lines(uid(of), Moment(0), bench.now())).into_iter();
        lines
            .map(|line| (line.place, line.text))
            .collect::<Vec<_>>()
    };
    let before = [1, 2].map(|of| all(&mut night(&bench), of));
    assert!(before[0].len() >= 20, "{before:?}");
    let mut merged = night(&bench);
    let files = merged.texts().len();
    merge_all(&store);
    assert!(files > ok(store.texts().list()).len());
    let mut written_anew = night(&bench);
    for of in [1, 2] {
        assert_eq!(all(&mut merged, of), before[of as usize - 1]);
    }
    assert!(ok(store.forget(uid(3))));
    for of in [1, 2] {
        assert_eq!(all(&mut written_anew, of), before[of as usize - 1]);
    }
}

/// The recorder's own absence is said for the whole host, also while it lasts.
#[test]
fn the_time_without_a_recorder_is_unrecorded() {
    let bench = Bench::new();
    let store = bench.store();
    store.beat();
    drop(Arc::into_inner(store));
    let down = bench.now();
    bench.pass(10 * MINUTE);
    let gaps = night(&bench).unrecorded(Moment(0), bench.now());
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert_eq!(
        (gaps[0].cause, gaps[0].lines),
        (GapCause::RecorderDown, None)
    );
    assert!(gaps[0].from <= down && gaps[0].to == bench.now());
    let up = bench.now();
    let store = bench.store();
    store.beat();
    let gaps = night(&bench).unrecorded(Moment(0), bench.now());
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert_eq!(gaps[0].to, up);
    assert!(
        night(&bench)
            .unrecorded(up.plus(1), bench.now().plus(5))
            .is_empty()
    );
    drop(store);
}

/// A segment that is missing is an error for that terminal and for no other.
#[test]
fn damage_is_said() {
    let bench = Bench::new();
    let store = bench.store();
    for of in [1, 2, 3] {
        let mut hand = Hand::new(&bench, &store, uid(of));
        hand.begin();
        hand.print("one\r\n");
        hand.end();
    }
    store.tick();
    let folder = bench.path().join("terminals").join(uid(1).to_string());
    let mut bytes = ok(fs::read(folder.join("0.seg")));
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    ok(fs::write(folder.join("0.seg"), bytes));
    let folder = bench.path().join("terminals").join(uid(3).to_string());
    ok(fs::write(folder.join("meta"), b"not a record"));
    let mut night = night(&bench);
    let end = bench.now();
    assert!(night.entries(uid(1), Moment(0), end, &mut |_| {}).is_err());
    assert!(night.entries(uid(2), Moment(0), end, &mut |_| {}).is_ok());
    let report = ok(night.report(Moment(0), end)).0;
    for of in [1, 3] {
        let says = report.missing.iter().any(|one| one.uids.contains(&uid(of)));
        assert!(says, "{of}: {:?}", report.missing);
    }
}

/// Whoever asks about a day hears of a gap that was written down the day after,
/// and does not read that day for it.
#[test]
fn a_gap_that_was_written_later_is_known() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("one\r\n");
    let asked = bench.pass(MINUTE);
    let gap = Gap {
        cause: GapCause::Unexplained,
        from: Moment(asked.0 - 30_000),
        to: Moment(asked.0 + 500_000),
        lines: None,
    };
    let paused = bench.pass(MINUTE);
    ok(store.pause(uid(1)));
    let resumed = bench.pass(MINUTE);
    ok(store.resume(uid(1)));
    bench.pass(20 * MINUTE);
    ok(hand.give(Event::Gap(gap)));
    hand.print("two\r\n");
    hand.end();
    store.beat();
    let mut night = night(&bench);
    let mut gaps = |from, to| ok(night.gaps(uid(1), from, to));
    assert_eq!(gaps(Moment(0), asked), [gap]);
    let pause = gaps(paused, Moment(paused.0 + 5));
    let is_it = |gap: &Gap| (gap.cause, gap.from, gap.to) == (GapCause::Paused, paused, resumed);
    assert_eq!(
        pause.iter().filter(|gap| is_it(gap)).count(),
        1,
        "{pause:?}"
    );
    assert!(gaps(Moment(resumed.0 + 600_000), bench.now()).is_empty());
}

/// The owner excluded a folder after an agent had been in it. The report says that
/// Git was not asked everywhere, but not where: the name of a folder can be what
/// nobody should read.
#[test]
fn an_excluded_folder_is_counted_and_not_named() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let agent = Record {
        argv: vec!["claude".to_owned()],
        ..record("t1")
    };
    ok(hand.give(Event::Record(Box::new(agent))));
    for folder in ["acme-private", "acme-private/deep"] {
        ok(hand.give(Event::Foreground(Some(Box::new(Foreground {
            name: "claude".to_owned(),
            cwd: format!("/clients/{folder}"),
            ..Foreground::default()
        })))));
        bench.pass(MINUTE);
    }
    hand.print("everything is built\r\n");
    bench.pass(12_000);
    store.beat();
    let settings = "[exclude]\ndirectories = [\"/clients/acme-private\"]\n";
    ok(fs::write(bench.path().join("config.toml"), settings));
    let report = ok(night(&bench).report(Moment(START), bench.now())).0;
    assert_eq!(report.rows.len(), 1, "{report:#?}");
    let json = ok(serde_json::to_string(&report));
    let text = yebisu_recall::report::plain::render(&report, 0);
    for told in [&json, &text] {
        assert!(!told.contains("acme"), "{told}");
    }
    assert!(json.contains("\"excluded\":2"), "{json}");
    assert!(
        text.contains("* not asked about 2 folders that you excluded\n"),
        "{text}"
    );
}
