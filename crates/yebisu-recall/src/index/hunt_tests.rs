use super::*;
use crate::{
    extract::Line,
    index::{
        IndexFile,
        tests::{Dice, Scan, build, line, ok, ranks, some, world},
    },
    model::Origin,
};
use std::collections::HashSet;

type Files = Vec<IndexFile<Vec<u8>>>;

/// The same lines in many files, cut where a text ends.
fn sample() -> (Files, Vec<(Origin, Line)>) {
    let mut world = world(&mut Dice(61), 4, 300_000);
    let mut files = Vec::new();
    let size = world.len() / 7;
    let mut start = 0;
    while start < world.len() {
        let end = (start + size).min(world.len());
        for uid in 1..=4 {
            let mut last = world[start..end].iter_mut().rev();
            let last = last.find(|(_, line)| line.place.uid.0[0] == uid);
            if let Some((_, line)) = last {
                line.joins_next = false;
            }
        }
        files.push(ok(IndexFile::open(build(&world[start..end]))));
        start = end;
    }
    (files, world)
}

/// The files' names do not start at 0.
const FIRST: u64 = 700;

fn file(files: &Files, id: u64) -> &IndexFile<Vec<u8>> {
    &files[(id - FIRST) as usize]
}

fn hunt(files: &Files, typed: &str, limits: &Limits) -> Hunt {
    let extents = files.iter().zip(FIRST..).map(|(file, id)| file.extent(id));
    Hunt::new(query(typed), extents, limits)
}

/// Does the work, and says how many files it needed.
fn run(files: &Files, mut hunt: Hunt) -> (Hunt, usize) {
    let mut opened = HashSet::new();
    while let Some(task) = hunt.next_task() {
        opened.insert(task.file());
        assert!(hunt.is_running() && !hunt.is_complete());
        hunt.done(ok(task.run(file(files, task.file()))));
    }
    assert!(hunt.is_complete());
    (hunt, opened.len())
}

fn query(typed: &str) -> Query {
    some(Query::new(typed))
}

/// A line's number counts from the start of its file.
fn places(ranks: &[Rank]) -> Vec<(bool, Moment, u64, crate::model::TerminalUid)> {
    ranks
        .iter()
        .map(|rank| (rank.agrees, rank.at, rank.seq, rank.uid))
        .collect()
}

#[test]
fn many_files_give_what_one_gives() {
    let (files, world) = sample();
    let scan = Scan::new(&world);
    for (typed, most) in [
        ("version", 9),
        ("e", 1),
        ("検索", 1),
        ("> layer", 9),
        ("not there", 9),
    ] {
        for hits in [1, 10, 50, 100_000] {
            let expected = scan.ranks(typed);
            let (hunt, opened) = run(&files, hunt(&files, typed, &Limits::new(hits)));
            let first = &expected[..hits.min(expected.len())];
            assert_eq!(places(&ranks(hunt.hits())), places(first), "{typed}");
            // Old files stay closed when new ones have enough.
            assert!(hits != 10 || opened <= most, "{typed}: {opened}");
            let (more, exact) = hunt.more();
            let left = (expected.len() - first.len()) as u64;
            assert!(!exact || more == left);
            assert!(
                exact || more < left * 9 + 90 && more * 9 + 90 > left,
                "{typed} {more} {left}"
            );
        }
    }
}

/// Two files end at the same moment: the later number wins, whichever file is
/// read first.
#[test]
fn files_that_end_together_are_both_read() {
    for numbers in [[1, 9], [9, 1]] {
        let file = |seq| build(&[(Origin::Core, line(1, 1_000, seq, "needle", false))]);
        let files: Files = numbers.map(|seq| ok(IndexFile::open(file(seq)))).into();
        let (hunt, opened) = run(&files, hunt(&files, "needle", &Limits::new(1)));
        assert_eq!((opened, hunt.hits()[0].rank.seq), (2, 9));
    }
}

/// Whoever is quicker: tasks of all files at once, done in any order.
#[test]
fn the_order_of_answers_does_not_matter() {
    let (files, _) = sample();
    let mut dice = Dice(62);
    for typed in ["layer", "> layer", "the version"] {
        let expected = run(&files, hunt(&files, typed, &Limits::new(300))).0;
        let mut hunt = hunt(&files, typed, &Limits::new(300));
        let mut running = Vec::new();
        loop {
            let wanted = dice.below(12) + 1;
            while running.len() < wanted
                && let Some(task) = hunt.next_task()
            {
                running.push(task);
            }
            if running.is_empty() {
                break;
            }
            let task = running.swap_remove(dice.below(running.len()));
            hunt.done(ok(task.run(file(&files, task.file()))));
        }
        assert!(hunt.is_complete() && hunt.hits() == expected.hits());
    }
}

/// A file that cannot be read costs its own hits, and one is told.
#[test]
fn a_broken_file_does_not_stop_the_others() {
    let (files, world) = sample();
    let expected = Scan::new(&world).ranks("the");
    for (broken, hits) in [(0, 20), (3, usize::MAX), (files.len() as u64 - 1, 20)] {
        let mut hunt = hunt(&files, "the", &Limits::new(hits));
        let mut seen = 0;
        while let Some(task) = hunt.next_task() {
            seen += usize::from(task.file() == FIRST + broken);
            // Its first task still works.
            if task.file() == FIRST + broken && seen > 1 {
                hunt.failed(task.file());
            } else {
                hunt.done(ok(task.run(file(&files, task.file()))));
            }
        }
        assert!(seen <= 2 && !hunt.is_running());
        // The oldest one is not needed for the newest hits.
        assert_eq!(hunt.is_complete(), broken == 0);
        assert!(!hunt.more().1 && !hunt.hits().is_empty());
        let newest = places(&expected[..20]);
        assert_eq!(places(&ranks(&hunt.hits()[..20])) == newest, broken < 4);
    }
}

#[test]
fn pages_run_through_all_files() {
    let (files, world) = sample();
    let expected = Scan::new(&world).ranks("> version");
    let mut shown = Vec::new();
    let mut last = None;
    loop {
        let mut limits = Limits::new(90);
        limits.below = last;
        let hunt = run(&files, hunt(&files, "> version", &limits)).0;
        shown.extend(ranks(hunt.hits()));
        assert!(shown.len() <= expected.len(), "a page came twice");
        last = hunt.hits().last().map(|hit| hit.rank);
        if last.is_none() {
            break;
        }
    }
    assert!(expected.len() > 200 && expected.iter().any(|rank| rank.agrees));
    assert_eq!(shown.len(), expected.len());
    let mut both = shown.iter().zip(&expected);
    if let Some((shown, expected)) = both.find(|(a, b)| places(&[**a]) != places(&[**b])) {
        panic!("{shown:?} instead of {expected:?}");
    }
}

#[test]
fn what_was_not_there_is_not_looked_for_again() {
    let mut lines: Vec<Line> = (0..5)
        .map(|at| line(1, at, at, "error here", false))
        .collect();
    lines[3].text = "errand".to_owned();
    let files: Files = lines
        .iter()
        .map(|line| ok(IndexFile::open(build(&[(Origin::Core, line.clone())]))))
        .collect();
    let fifty = Limits::new(50);
    let hunt = |typed: &str| hunt(&files, typed, &fifty);
    let (before, opened) = run(&files, hunt("erro"));
    assert_eq!(
        (opened, before.hits().len(), before.more()),
        (5, 4, (0, true))
    );
    let (after, opened) = run(&files, hunt("error").knowing(&before));
    assert_eq!((opened, after.hits().len()), (4, 4));
    // It was asked for something else, not to its end, or only in part.
    assert_eq!(run(&files, hunt("er").knowing(&before)).1, 5);
    let mut begun = hunt("erro");
    for _ in 0..3 {
        begun.next_task();
    }
    assert!(!begun.is_complete() && !begun.more().1);
    assert_eq!(run(&files, hunt("error").knowing(&begun)).1, 5);
    let limits = Limits {
        below: Some(before.hits()[2].rank),
        ..fifty
    };
    let page = run(&files, self::hunt(&files, "erro", &limits)).0;
    assert_eq!(page.hits().len(), 1);
    assert_eq!(run(&files, hunt("error").knowing(&page)).1, 5);
}
