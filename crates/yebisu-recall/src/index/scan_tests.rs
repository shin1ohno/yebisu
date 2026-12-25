use crate::{
    extract::Line,
    index::{
        Hunt, IndexFile, Limits, Query,
        marked::END,
        tests::{Dice, Scan, build, line, ok, ranks, search_all, some, world},
        unit::Folded,
    },
    model::Origin,
    normal::fold,
};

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
            assert_eq!(hunt.is_running(), !running.is_empty());
            if running.is_empty() {
                break;
            }
            assert!(!hunt.is_complete());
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
        asked.get() > 2
    };
    let found = ok(file.search(&query("the"), &Limits::new(100_000), cancel));
    assert!(!found.complete && !found.exact && !found.hits.is_empty() && found.more > 0);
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

/// Two terminals wrote at the same moment: the later number wins, whichever
/// unit is read first.
#[test]
fn hits_of_one_moment_are_told_apart() {
    for (first, second) in [(1, 9), (9, 1)] {
        let lines = [
            line(1, 1_000, first, "needle", false),
            line(2, 1_000, second, "needle", false),
        ];
        let found = ok(file_of(&lines).search(&query("needle"), &Limits::new(1), || false));
        assert_eq!(found.hits[0].rank.seq, 9);
        assert_eq!((found.more, found.exact), (1, true));
    }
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
        ok(file.unit(ok(file.entry(*id)))).fold(&mut folded);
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
