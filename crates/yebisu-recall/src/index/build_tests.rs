use super::*;
use crate::{
    index::{
        Query,
        tests::{Dice, build, line, ok, search_all, some, uid, world},
    },
    model::Place,
};

type Lines = Vec<(Origin, Line)>;

fn open(files: &[Vec<u8>]) -> Vec<IndexFile<&[u8]>> {
    files
        .iter()
        .map(|file| ok(IndexFile::open(&file[..])))
        .collect()
}

fn sample(seed: u64, bytes: usize) -> Lines {
    world(&mut Dice(seed), 5, bytes)
}

/// Whatever the parts, and even inside a text that runs on.
#[test]
fn merging_gives_the_file_that_would_have_been_written_at_once() {
    let mut lines = sample(71, 250_000);
    lines[500].1.text = "a long line ".repeat(3_000);
    let whole = build(&lines);
    let mut dice = Dice(72);
    for parts in [1, 2, 9] {
        let mut ends: Vec<usize> = (1..parts).map(|_| dice.below(lines.len())).collect();
        ends.extend([0, lines.len()]);
        ends.sort_unstable();
        let files: Vec<Vec<u8>> = ends.windows(2).map(|w| build(&lines[w[0]..w[1]])).collect();
        let merged = some(ok(rewrite(&open(&files), |_| true)));
        assert!(merged == whole, "{parts}");
    }
}

/// How the lines of different terminals were mixed leaves no trace either.
#[test]
fn only_the_order_within_a_terminal_counts() {
    let mut lines = sample(73, 120_000);
    let mixed = build(&lines);
    lines.sort_by_key(|(_, line)| Reverse(line.place.uid));
    assert!(build(&lines) == mixed);
}

#[test]
fn a_forgotten_terminal_leaves_no_trace() {
    let mut lines = sample(74, 250_000);
    // Its words are everywhere in its text, so its grams are frequent there.
    for (_, line) in &mut lines {
        if line.place.uid == uid(3) {
            line.text.push_str(" quetzalcoatl");
        }
    }
    let whole = build(&lines);
    let rest: Lines = lines
        .iter()
        .filter(|(_, line)| line.place.uid != uid(3))
        .cloned()
        .collect();
    let file = open(std::slice::from_ref(&whole));
    assert!(
        search_all(&file[0], &some(Query::new("quetzal")))
            .hits
            .len()
            > 100
    );
    let without = some(ok(rewrite(&file, |stream| stream.uid != uid(3))));
    // Byte for byte the file of somebody who never had that terminal.
    assert!(without == build(&rest));
    assert!(!without.windows(16).any(|bytes| bytes == [3; 16]));
    let file = open(std::slice::from_ref(&without));
    let marked = "quetzalcoatl";
    let (grams, _) = ok(file[0].candidates(marked));
    assert!(grams.is_empty());
    assert!(ok(rewrite(&file, |_| false)).is_none());
}

#[test]
fn a_match_across_two_files_is_found_once_they_are_one() {
    let first = build(&[(Origin::Core, line(1, 1, 1, "the first half and", true))]);
    let second = build(&[(Origin::Core, line(1, 2, 2, "the second half", false))]);
    let files = [first, second];
    let query = some(Query::new("half and the second"));
    assert!(
        open(&files)
            .iter()
            .all(|file| search_all(file, &query).hits.is_empty())
    );
    let merged = some(ok(rewrite(&open(&files), |_| true)));
    assert_eq!(
        search_all(&ok(IndexFile::open(merged)), &query).hits.len(),
        1
    );
}

#[test]
fn a_builder_says_when_a_file_is_large_enough() {
    let mut builder = ok(Builder::new());
    assert!(builder.is_empty() && !builder.is_full());
    let line = line(1, 0, 0, &"words ".repeat(1_300), false);
    ok(builder.push(Origin::Core, &line));
    assert!(builder.text_bytes() >= 7_800 && !builder.is_empty());
    // As if it had taken that much.
    builder.text = FULL - 10_000;
    assert!(!builder.is_full());
    (0..3).for_each(|_| ok(builder.push(Origin::Core, &line)));
    assert!(builder.is_full());
    builder.text = MAX_TEXT - 10_000;
    ok(builder.push(Origin::Core, &line));
    let results: Vec<_> = (0..3).map(|_| builder.push(Origin::Core, &line)).collect();
    assert!(matches!(results[2], Err(Error::TooLarge { .. })));
}

#[test]
fn many_small_terminals_fit() {
    let mut lines = Lines::new();
    for number in 0..3_000_u64 {
        let mut one = line(
            1,
            number,
            1,
            &format!("terminal {number} says hello"),
            false,
        );
        let mut name = [0; 16];
        name[..8].copy_from_slice(&(number * 7_919 % 3_000).to_be_bytes());
        one.place = Place {
            uid: TerminalUid(name),
            ..one.place
        };
        lines.push((Origin::CodexRecord, one));
    }
    let file = ok(IndexFile::open(build(&lines)));
    assert_eq!(file.streams().len(), 3_000);
    assert_eq!(
        search_all(&file, &some(Query::new("says hello")))
            .hits
            .len(),
        3_000
    );
    let hits = search_all(&file, &some(Query::new("Terminal 1234 says"))).hits;
    assert_eq!(
        (hits.len(), hits[0].rank.at, hits[0].origin),
        (1, Moment(1_234), Origin::CodexRecord)
    );
}

#[test]
fn frequent_grams_are_told_from_the_others() {
    let stems: Vec<u32> = (0..5_000_u64)
        .map(|at| (at * 0x1_0001 % (1 << 31)) as u32)
        .collect();
    let frequent = Frequent::new(&stems);
    assert!(stems.iter().all(|stem| frequent.has(*stem)));
    assert!(!frequent.has(5) || stems.contains(&5));
    assert!(!Frequent::new(&[]).has(0));
}
