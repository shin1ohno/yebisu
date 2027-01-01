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
fn run(files: &Files, hunt: Hunt) -> (Hunt, usize) {
    let (hunt, opened) = run_all(files, hunt);
    assert!(hunt.is_complete());
    (hunt, opened)
}

fn run_all(files: &Files, mut hunt: Hunt) -> (Hunt, usize) {
    let mut opened = HashSet::new();
    while let Some(task) = hunt.next_task() {
        opened.insert(task.file());
        assert!(hunt.is_running() && !hunt.is_complete());
        hunt.done(ok(task.run(file(files, task.file()))));
    }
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

/// Two files end at the same moment: the greater name wins, whichever file is
/// read first.
#[test]
fn files_that_end_together_are_both_read() {
    let file = build(&[(Origin::Core, line(1, 1_000, 1, "needle", false))]);
    let files: Files = vec![ok(IndexFile::open(file.clone())), ok(IndexFile::open(file))];
    let extents = |order: [usize; 2]| order.map(|at| files[at].extent(FIRST + at as u64));
    for order in [[0, 1], [1, 0]] {
        let hunt = Hunt::new(query("needle"), extents(order), &Limits::new(1));
        let (hunt, opened) = run(&files, hunt);
        assert_eq!((opened, hunt.hits()[0].rank.file), (2, FIRST + 1));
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

/// The newest file goes first. Once there are enough hits, nobody waits for
/// those who read older text.
#[test]
fn a_common_word_is_found_without_the_others() {
    let (files, _) = sample();
    let expected = run(&files, hunt(&files, "e", &Limits::new(1))).0;
    let mut hunt = hunt(&files, "e", &Limits::new(1));
    let run = |task: &Task| ok(task.run(file(&files, task.file())));
    let first = some(hunt.next_task());
    assert_eq!(first.file(), FIRST + files.len() as u64 - 1);
    assert!(hunt.next_task().is_none() && hunt.is_running() && !hunt.is_complete());
    hunt.done(run(&first));
    let others: Vec<Task> = (0..6).map_while(|_| hunt.next_task()).collect();
    assert_eq!(others.len(), 6);
    hunt.done(run(&others[0]));
    assert!(hunt.is_complete() && !hunt.is_running() && hunt.next_task().is_none());
    assert_eq!(hunt.hits(), expected.hits());
    others[1..].iter().for_each(|task| hunt.done(run(task)));
    assert!(hunt.is_complete() && hunt.hits() == expected.hits());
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
                hunt.failed(&task);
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

/// The lines of one entry of a session record share their place. When they are
/// in two files, a page may still end between them.
#[test]
fn no_hit_is_lost_between_pages() {
    let file = |text| build(&[(Origin::ClaudeRecord, line(1, 5, 3, text, false))]);
    let files: Files = ["needle one", "needle two"]
        .map(|text| ok(IndexFile::open(file(text))))
        .into();
    let mut limits = Limits::new(1);
    let mut shown = Vec::new();
    for left in [1, 0, 0] {
        let hunt = run(&files, hunt(&files, "needle", &limits)).0;
        assert_eq!(hunt.more().0, left);
        limits.below = hunt.hits().last().map(|hit| hit.rank);
        shown.extend(hunt.hits().iter().map(|hit| hit.text.clone()));
    }
    assert_eq!(shown, ["needle two", "needle one"]);
}

/// A record without dates has one moment for all its lines.
#[test]
fn a_common_word_at_one_moment_is_found_at_once() {
    let words = "the quick brown fox jumps over the lazy dog";
    let lines: Vec<_> = (0..20_000)
        .map(|at| (Origin::CodexRecord, line(1, 77, at / 9, words, false)))
        .collect();
    let files = vec![ok(IndexFile::open(build(&lines)))];
    let (mut hunt, _) = run(&files, hunt(&files, "the", &Limits::new(50)));
    let read = hunt.files[0].all.read;
    assert!(read < 10, "{read} units");
    let newest: Vec<u64> = hunt.hits().iter().map(|hit| hit.rank.line).collect();
    assert_eq!(newest, (19_950..20_000).rev().collect::<Vec<_>>());
    // Nor does the page after it start at the end.
    for page in 1..=3 {
        let mut limits = Limits::new(5_000);
        limits.below = hunt.hits().last().map(|hit| hit.rank);
        hunt = run(&files, self::hunt(&files, "the", &limits)).0;
        assert_eq!(hunt.hits().len(), 5_000);
        let read = hunt.files[0].all.read;
        assert!(read < 60, "page {page}: {read} units");
    }
}

/// Where terminals go first, the pages say what sorting everything says, and a page
/// that terminals fill reads no session record.
#[test]
fn terminals_go_before_records_on_every_page() {
    let some_of = |origin: Origin, from: u64| {
        let all = (from..from + 300).map(move |at| {
            let text = if at % 3 == 0 {
                "kiln > hot"
            } else {
                "kiln hot"
            };
            (
                origin,
                line(1 + usize::from(origin.replays()), at, at, text, false),
            )
        });
        all.collect::<Vec<_>>()
    };
    let (core, claude) = (Origin::Core, Origin::ClaudeRecord);
    // The terminal's are the oldest and the newest but for the last records.
    let lines = [
        some_of(core, 0),
        some_of(claude, 300),
        some_of(core, 600),
        some_of(claude, 900),
    ];
    let mixed = lines[1..3].concat();
    let files: Files = [&lines[0], &mixed, &lines[3]]
        .map(|lines| ok(IndexFile::open(build(lines))))
        .into();
    for typed in ["kiln", "kiln > hot"] {
        let signs = typed.contains('>');
        let mut wanted: Vec<(bool, bool, u64)> = lines
            .iter()
            .flatten()
            .map(|(origin, line)| {
                let agrees = !signs || line.text.contains('>');
                (agrees, origin.replays(), line.place.at.0)
            })
            .collect();
        wanted.sort_unstable_by_key(|hit| Reverse(*hit));
        for most in [7, 250, 2_000] {
            let (mut limits, mut behind) = (Limits::new(most), false);
            let mut shown = Vec::new();
            loop {
                let hunt = hunt(&files, typed, &limits).terminals_first(behind);
                let (hunt, _) = run(&files, hunt);
                let hits = hunt.hits().iter();
                let rank = |hit: &Hit| (hit.rank.agrees, hit.origin.replays(), hit.rank.at.0);
                shown.extend(hits.map(rank));
                match hunt.hits().last() {
                    Some(last) if hunt.hits().len() == most => {
                        limits.below = Some(last.rank);
                        behind = !last.origin.replays();
                    }
                    _ => break,
                }
            }
            assert_eq!(shown, wanted, "{typed}, {most}");
        }
    }
    let first = hunt(&files, "kiln", &Limits::new(7)).terminals_first(false);
    let (first, _) = run(&files, first);
    assert_eq!(first.files[2].all.read, 0);
}

/// Whoever drops the hunt need not wait for its tasks.
#[test]
fn a_task_ends_with_its_hunt() {
    let (files, _) = sample();
    let mut hunt = hunt(&files, "not there", &Limits::new(50));
    let first = some(hunt.next_task());
    hunt.done(ok(first.run(file(&files, first.file()))));
    let mut hunt = self::hunt(&files, "e", &Limits::new(100_000));
    let mut longest: Option<Task> = None;
    while let Some(task) = hunt.next_task() {
        hunt.done(ok(task.run(file(&files, task.file()))));
        let units = |task: &Task| match &task.work {
            Work::LookUp => 0,
            Work::Read(units) => units.len(),
        };
        if longest
            .as_ref()
            .is_none_or(|longest| units(longest) < units(&task))
        {
            longest = Some(task);
        }
    }
    let task = some(longest);
    let run = |task: &Task| ok(task.run(file(&files, task.file()))).gained.units;
    assert!(run(&task) > 10);
    drop(hunt);
    assert_eq!(run(&task), 0);
}

/// The asterisk of a turning sign is not in the text, that of a list may be.
#[test]
fn what_is_nowhere_with_an_asterisk_is_looked_for_without_it() {
    let texts = [
        "Galloping (39m 53s",
        "* main",
        "main street",
        "Galloping (1s",
    ];
    let files: Files = texts
        .iter()
        .zip(0..)
        .map(|(text, at)| build(&[(Origin::Core, line(1, at, at, text, false))]))
        .map(|file| ok(IndexFile::open(file)))
        .collect();
    let one = Limits::new(1);
    let find = |typed: &str, limits: &Limits| run(&files, hunt(&files, typed, limits)).0;
    let texts = |hunt: &Hunt| -> Vec<String> {
        let hits = hunt.hits().iter();
        hits.map(|hit| hit.text.clone()).collect()
    };
    let fifty = Limits::new(50);
    assert_eq!(texts(&find("* main", &fifty)), ["* main"]);
    assert_eq!(texts(&find("*main", &fifty)), ["* main"]);
    assert!(texts(&find("*gallop", &fifty)).is_empty());
    assert!(texts(&find("* trotting", &fifty)).is_empty());
    let first = find(" * gallop", &one);
    assert_eq!(texts(&first), ["Galloping (1s"]);
    assert!(first.more().0 > 0);
    // The page after it asks for what was found.
    let below = Limits {
        below: first.hits().last().map(|hit| hit.rank),
        ..one
    };
    let extents = files.iter().zip(FIRST..).map(|(file, id)| file.extent(id));
    let next = run(&files, Hunt::new(first.query().clone(), extents, &below)).0;
    assert_eq!(texts(&next), ["Galloping (39m 53s"]);
    // With the asterisk there was nothing, which says nothing of the words.
    let known = find("* gallo", &fifty);
    let after = hunt(&files, "* gallop", &fifty).knowing(&known);
    assert_eq!(texts(&run(&files, after).0).len(), 2);
    let known = find("*gallop", &fifty);
    let after = hunt(&files, "* gallop", &fifty).knowing(&known);
    assert_eq!(texts(&run(&files, after).0).len(), 2);
    // A file that did not read is not asked again.
    let mut broken = hunt(&files, "* gallop", &fifty);
    let newest = some(broken.next_task());
    assert_eq!(newest.file(), FIRST + 3);
    broken.failed(&newest);
    let (broken, _) = run_all(&files, broken);
    assert_eq!(texts(&broken), ["Galloping (39m 53s"]);
    assert!(!broken.is_complete());
}
