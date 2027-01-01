use super::BACK;
use crate::{
    extract::Line,
    index::{
        Hunt, IndexFile, Limits, Query, Source, Task,
        directory::{Directory, Entry, SMALL},
        marked::END,
        tests::{Dice, Scan, build, line, ok, ranks, search_all, some, uid, world},
        unit::{Folded, Goes, Spot, write},
    },
    model::{Moment, Origin},
    normal::fold,
};
use std::cmp::Reverse;

fn query(typed: &str) -> Query {
    some(Query::new(typed))
}

fn file_of(lines: &[Line]) -> IndexFile<Vec<u8>> {
    let lines: Vec<_> = lines
        .iter()
        .map(|line| (Origin::Core, line.clone()))
        .collect();
    ok(IndexFile::open(build(&lines)))
}

fn sample() -> (IndexFile<Vec<u8>>, Scan) {
    let world = world(&mut Dice(51), 4, 300_000);
    let file = ok(IndexFile::open(build(&world)));
    assert!(!file.directory.buckets.is_empty());
    (file, Scan::new(&world))
}

/// Several tasks at once, done in any order, change nothing.
#[test]
fn the_order_of_the_work_does_not_matter() {
    let (file, scan) = sample();
    let mut dice = Dice(52);
    for length in [1, 1, 2, 3, 5, 9, 30, 90] {
        let query = query(&format!("e{}", scan.phrase(&mut dice, length)));
        let limits = Limits::new(dice.below(60) + 1);
        let whole = ok(file.search(&query, &limits, || false));
        let mut hunt = Hunt::new(query, [file.extent(0)], &limits);
        let mut running = Vec::new();
        loop {
            while running.len() < 4
                && let Some(task) = hunt.next_task()
            {
                running.push(task);
            }
            if running.is_empty() {
                break;
            }
            let task = running.swap_remove(dice.below(running.len()));
            hunt.done(ok(task.run(&file)));
        }
        assert!(hunt.is_complete());
        assert_eq!(hunt.hits(), whole.hits);
    }
}

#[test]
fn a_cancelled_search_says_so() {
    let (file, _) = sample();
    let asked = std::cell::Cell::new(0);
    let cancel = || {
        asked.set(asked.get() + 1);
        asked.get() > 9
    };
    let found = ok(file.search(&query("the"), &Limits::new(100_000), cancel));
    assert!(!found.complete && !found.exact && !found.hits.is_empty() && found.more > 0);
    // It is asked before every unit.
    asked.set(0);
    let never = || {
        asked.set(asked.get() + 1);
        false
    };
    assert!(ok(file.search(&query("the"), &Limits::new(100_000), never)).complete);
    assert!(asked.get() > file.units(), "{} times", asked.get());
    let none = ok(file.search(&query("the"), &Limits::new(0), || false));
    assert!(none.hits.is_empty() && none.complete && !none.exact);
}

/// Page after page gives every hit once, also with signs that split them in two.
#[test]
fn pages_go_on_where_the_last_one_ended() {
    let (file, scan) = sample();
    for typed in ["version", "e", "> the", "索引", "x | e"] {
        let expected = scan.ranks(typed);
        let query = query(typed);
        let mut limits = Limits::new(37);
        let mut pages = Vec::new();
        loop {
            let found = ok(file.search(&query, &limits, || false));
            assert!(found.complete);
            pages.extend(ranks(&found.hits));
            assert!(pages.len() <= expected.len(), "a page came twice");
            let left = (expected.len() - pages.len()) as u64;
            assert!(!found.exact || found.more == left);
            // Not more than a guess, but not a wild one.
            assert!(found.more <= left * 9 + 90 && found.more * 9 + 90 >= left);
            match found.hits.last() {
                Some(last) => limits.below = Some(last.rank),
                None => break,
            }
        }
        assert_eq!(pages, expected, "{typed}");
        assert!(
            typed == "x | e" || expected.len() > 200,
            "{typed}: {}",
            expected.len()
        );
    }
}

/// A terminal that says little has units that span hours. Its old lines do not
/// come before newer ones of others.
#[test]
fn the_order_is_by_line_not_by_unit() {
    let mut lines = Vec::new();
    for at in 0..600 {
        let busy = "words that fill a unit fast ".repeat(5);
        lines.push(line(1, at * 60_000, at, &format!("{busy} needle"), false));
        if at % 7 == 0 {
            lines.push(line(2, at * 60_000 + 30_000, at, "a quiet needle", false));
        }
    }
    let file = file_of(&lines);
    let found = ok(file.search(&query("needle"), &Limits::new(50), || false));
    let mut expected: Vec<u64> = lines.iter().map(|line| line.place.at.0).collect();
    expected.sort_unstable_by(|a, b| b.cmp(a));
    let moments: Vec<u64> = found.hits.iter().map(|hit| hit.rank.at.0).collect();
    assert_eq!(moments, expected[..50]);
    assert!(found.hits.iter().any(|hit| hit.text == "a quiet needle"));
}

/// Two terminals wrote at the same moment: one of them goes first, and the other
/// is known to be there.
#[test]
fn hits_of_one_moment_are_told_apart() {
    let lines = [
        line(1, 1_000, 9, "needle", false),
        line(2, 1_000, 1, "needle", false),
        line(1, 1_000, 5, "needle", false),
    ];
    let file = file_of(&lines);
    let order = |hits: usize| {
        let found = ok(file.search(&query("needle"), &Limits::new(hits), || false));
        assert!(found.complete && found.hits.len() as u64 + found.more <= 3);
        let hits = found.hits.iter().map(|hit| hit.rank);
        hits.map(|rank| (rank.uid, rank.seq)).collect::<Vec<_>>()
    };
    assert_eq!(order(9), [(uid(2), 1), (uid(1), 5), (uid(1), 9)]);
    assert_eq!(order(1), [(uid(2), 1)]);
}

/// What was not read is not counted, however little it is.
#[test]
fn a_guess_is_not_a_count() {
    let lines = [
        line(1, 2_000, 1, "needle", false),
        line(2, 1_000, 2, "needle", false),
    ];
    let found = ok(file_of(&lines).search(&query("needle"), &Limits::new(1), || false));
    assert_eq!((found.more, found.exact, found.complete), (1, false, true));
}

/// Phrases over the ends of units and of the parts of long lines.
#[test]
fn no_phrase_is_lost_where_text_is_cut() {
    let mut dice = Dice(53);
    // Every phrase of twelve letters is somewhere once.
    let mut word = || -> String {
        let letters = b"abcdefghijklmnopqrstuvwxyz";
        (0..9)
            .map(|_| char::from(letters[dice.below(26)]))
            .collect()
    };
    let mut long = String::new();
    while long.len() < 60_000 {
        long.push_str(&word());
        long.push_str(" 検");
    }
    let mut lines = vec![line(1, 1, 1, &long, true)];
    for at in 0..2_000 {
        lines.push(line(
            1,
            at + 2,
            at,
            &format!("{} {}", word(), word()),
            at % 50 != 49,
        ));
    }
    let file = file_of(&lines);
    let mut plain = String::new();
    for line in &lines {
        fold(&line.text, &mut plain);
        if !line.joins_next {
            plain.push(END);
        }
    }
    let starts: Vec<usize> = plain.char_indices().map(|(at, _)| at).collect();
    let mut phrases = 0;
    let mut look = |end: usize, length: usize| {
        let Some(start) = end.checked_sub(length) else {
            return;
        };
        let phrase = &plain[starts[start]..starts[end]];
        if !phrase.contains(END) {
            phrases += 1;
            let found = search_all(&file, &query(phrase));
            assert_eq!(found.hits.len(), 1, "{length} before {end}");
        }
    };
    // Every phrase that ends just behind a cut, where the least of it is in the
    // unit; and here and there.
    let mut cut = 0;
    for id in file.directory.units_of(0) {
        let mut folded = Folded::default();
        ok(ok(file.unit(ok(file.entry(*id)))).fold(&mut folded));
        for length in [12, 63, 64, 65, 66, 67, 300, 9_000] {
            (1..4).for_each(|more| look(cut + more, length));
        }
        cut += folded.text[folded.own..].chars().count();
    }
    assert_eq!(cut, starts.len());
    for length in [12, 65, 300] {
        (length..starts.len())
            .step_by(1_997)
            .for_each(|end| look(end, length));
    }
    assert!(phrases > 200, "{phrases}");
}

/// Many units, all of which may hold the end of a pasted phrase: its front says
/// that none holds the whole.
#[test]
fn the_front_of_a_long_phrase_counts_too() {
    let end = "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace";
    // Longer than what a unit repeats of the one before.
    let middle = "called `Result::unwrap()` on an `Err` value: a message that says at length why";
    let place = |at: u64| {
        format!(
            "src/{}{}.rs:{at}:5",
            "part".repeat(at as usize % 7),
            at % 50
        )
    };
    let lines: Vec<Line> = (0..6_000)
        .map(|at| {
            let text = match at % 3 {
                0 => format!("thread 'main' panicked at {}:", place(at)),
                1 => middle.to_owned(),
                _ => end.to_owned(),
            };
            line(1, at * 100, at, &text, at % 3 < 2)
        })
        .collect();
    let file = file_of(&lines);
    let search = |typed: &str| {
        let mut hunt = Hunt::new(query(typed), [file.extent(0)], &Limits::new(50));
        let task = some(hunt.next_task());
        hunt.done(ok(task.run(&file)));
        let mut tasks = 0;
        while let Some(task) = hunt.next_task() {
            hunt.done(ok(task.run(&file)));
            tasks += 1;
        }
        (tasks, hunt.hits().len())
    };
    let paste = |place: &str| format!("thread 'main' panicked at {place}:\n{middle}\n{end}");
    assert_eq!(search(&paste("tests/never.rs:12:5")), (0, 0));
    // A phrase may run on through many units with little text.
    let (tasks, hits) = search(&paste(&place(4_821)));
    assert!(tasks < 4 && hits == 1, "{tasks}");
    // Every message that begins in one unit and ends in the next is there.
    let mut across = 0;
    for unit in &file.directory.units {
        let at = unit.before - unit.before % 3;
        if at < unit.before {
            let (_, hits) = search(&paste(&place(u64::from(at))));
            assert_eq!(hits, 1, "{at}");
            across += 1;
        }
    }
    assert!(across > 10, "{across}");
}

/// A file with these lines in every unit and with a right checksum everywhere.
fn made_up(units: u32, rows: usize, text: &str) -> IndexFile<Vec<u8>> {
    let spot = Spot {
        at: Moment(5),
        seq: 1,
        until: Moment(5),
    };
    let lines = vec![(text.len(), Goes::Ends, spot); rows];
    let content = write("", &lines, &text.repeat(rows), Moment(5));
    let frame = ok(zstd::bulk::compress(&content, 1));
    let mut directory = Directory {
        streams: vec![(uid(1), Origin::Core)],
        ..Directory::default()
    };
    let mut out = Vec::new();
    for number in (0..units).rev() {
        directory.units.push(Entry {
            at: out.len() as u32,
            packed: frame.len() as u32,
            unpacked: content.len() as u32,
            sum: crc32fast::hash(&frame),
            stream: 0,
            number,
            lines: rows as u32,
            before: 0,
            first: Moment(5),
            last: Moment(5),
        });
        out.extend_from_slice(&frame);
    }
    directory.end = out.len() as u32;
    ok(directory.write(&mut out));
    ok(IndexFile::open(out))
}

/// Files that somebody made to keep a reader busy.
#[test]
fn a_unit_costs_no_more_than_one_of_ours() {
    let search =
        |file: &IndexFile<Vec<u8>>| file.search(&query("error"), &Limits::new(9), || false);
    // Every unit of a large file without lists would have to be read.
    let found = ok(search(&made_up(2_000, 1, "an error")));
    assert!(found.hits.is_empty() && found.exact);
    assert_eq!(ok(search(&made_up(20, 1, "an error"))).hits.len(), 9);
    // More text than a unit gets, in all or in a line, and text that folds to
    // more.
    let blanks = " ".repeat(14_000);
    assert!(search(&made_up(1, 3, &blanks)).is_ok());
    assert!(search(&made_up(1, 4, &blanks)).is_err());
    assert!(search(&made_up(1, 1, &" ".repeat(17_000))).is_err());
    assert!(search(&made_up(1, 1, &"\u{fdfa}".repeat(5_000))).is_err());
    assert!(search(&made_up(1, 1, &"\u{fdfa}".repeat(500))).is_ok());
}

/// A line a day: each is a unit. A phrase is followed through as many as the
/// front of it is looked for in.
#[test]
fn a_phrase_may_run_through_many_units() {
    const DAY: u64 = 86_400_001;
    let words: Vec<String> = (0..70).map(|at| format!("w{at:02}.")).collect();
    let lines = words.iter().zip(0..);
    let lines: Vec<Line> = lines
        .map(|(word, at)| line(1, at * DAY, at, word, true))
        .collect();
    let file = file_of(&lines);
    assert_eq!(file.units(), 70);
    let found = |words: &[String]| search_all(&file, &query(&words.concat())).hits;
    for start in 0..=5 {
        let hits = found(&words[start..start + BACK + 1]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rank.line, (start + BACK) as u64);
    }
    // Further than anybody reads on.
    assert!(found(&words[..BACK + 2]).is_empty());
}

/// Units with much more text than most: a task gives back what is too much for
/// it, and nothing is lost.
#[test]
fn a_task_does_only_so_much() {
    let wide = format!("needle{}", " ".repeat(16_000));
    let lines: Vec<Line> = (0..300).map(|at| line(1, at, at, &wide, false)).collect();
    let file = file_of(&lines);
    let hunt = |hits: usize| Hunt::new(query("needle"), [file.extent(0)], &Limits::new(hits));
    // Another file has a hit for each of them, so that a page ends among those
    // that were given back.
    let short: Vec<Line> = (0..300)
        .map(|at| line(2, at, at, "needle", false))
        .collect();
    let files = [&file, &file_of(&short)];
    for hits in [1_000, 340] {
        let extents = [files[0].extent(0), files[1].extent(1)];
        let mut hunt = Hunt::new(query("needle"), extents, &Limits::new(hits));
        let mut given_back = 0;
        while let Some(task) = hunt.next_task() {
            let done = ok(task.run(files[task.file() as usize]));
            given_back += usize::from(!done.gained.left.is_empty());
            hunt.done(done);
        }
        let found = hunt.hits().iter().map(|hit| hit.rank);
        let found: Vec<_> = found.map(|rank| (rank.at.0, rank.file)).collect();
        let expected = (0..300).rev().flat_map(|at| [(at, 1), (at, 0)]);
        assert_eq!(found, expected.take(hits).collect::<Vec<_>>());
        assert!(given_back > 0 && hunt.is_complete());
    }
    // Unless the file turned out to be damaged meanwhile.
    let mut hunt = hunt(1_000);
    let mut before: Option<Task> = None;
    while let Some(task) = hunt.next_task() {
        let done = ok(task.run(&file));
        if let (false, Some(before)) = (done.gained.left.is_empty(), &before) {
            hunt.failed(before);
            hunt.done(done);
            assert!(hunt.next_task().is_none() && !hunt.is_complete());
            return;
        }
        hunt.done(done);
        before = Some(task);
    }
    panic!("nothing was given back");
}

/// Files from before had units that end together in another order.
#[test]
fn an_older_file_gives_the_same_hits() {
    let words = "needle in one of many rows ".repeat(4);
    let lines: Vec<Line> = (0..800)
        .map(|at| line(at as usize % 3 + 1, 77, at, &words, false))
        .collect();
    let file = file_of(&lines);
    let mut units = file.directory.units.clone();
    assert!((6..=SMALL).contains(&units.len()));
    units.sort_by_key(|unit| (unit.stream, Reverse(unit.number)));
    let mut out = Vec::new();
    for unit in &mut units {
        let mut frame = vec![0; unit.packed as usize];
        ok(file.source.read_at(u64::from(unit.at), &mut frame));
        unit.at = out.len() as u32;
        out.extend(frame);
    }
    let older = Directory {
        streams: file.directory.streams.clone(),
        units,
        end: out.len() as u32,
        ..Directory::default()
    };
    ok(older.write(&mut out));
    let older = ok(IndexFile::open(out));
    for hits in [1, 40, 500] {
        let search = |file: &IndexFile<Vec<u8>>| {
            ok(file.search(&query("needle"), &Limits::new(hits), || false)).hits
        };
        assert_eq!(search(&older), search(&file));
    }
}
