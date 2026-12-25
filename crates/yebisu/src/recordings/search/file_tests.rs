use super::*;
use crate::recordings::test_support::{HOST, lines, ok, record, some, uid};
use yebisu_recall::{index::Builder, model::Place};

fn line(seq: u64, text: &str, joins_next: bool) -> Line {
    Line {
        place: Place {
            uid: uid(1),
            at: Moment(seq * 10),
            seq,
        },
        until: Moment(seq * 10 + 5),
        text: text.into(),
        joins_next,
    }
}

fn file(lines: Vec<Line>) -> Lines {
    Lines::from(uid(1), Origin::Core, lines)
}

fn all(file: &Lines, typed: &str) -> Found {
    file.search(&some(Query::new(typed)), &Limits::new(10_000), &|| false)
}

fn found(file: &Lines, typed: &str) -> Vec<(u64, String)> {
    let found = all(file, typed);
    assert!(found.complete && found.more == 0);
    let hits = found.hits.into_iter();
    hits.map(|hit| (hit.rank.seq, hit.text[hit.found].to_owned()))
        .collect()
}

#[test]
fn a_line_is_found_once_the_newest_first_as_it_was_written() {
    let file = file(vec![
        line(1, "Error: ＡＢＣ failed", false),
        line(2, "nothing", false),
        line(3, "abc abc abc", false),
        line(4, "", false),
        line(5, "夜の abc", false),
    ]);
    let expected = [(5, "abc".into()), (3, "abc".into()), (1, "ＡＢＣ".into())];
    assert_eq!(found(&file, "ａbc"), expected);
    assert!(
        found(&file, "abcnothing").is_empty(),
        "lines apart are not one"
    );
    assert!(Query::new(" \n│").is_none());
}

#[test]
fn words_across_rows_that_belong_together_are_found() {
    let file = file(vec![
        line(1, "│ the quick bro", true),
        line(2, "wn fox │", true),
        line(3, "jumps", false),
        line(4, "over", false),
    ]);
    assert_eq!(found(&file, "brown"), [(2, "bro\nwn".into())]);
    assert_eq!(
        found(&file, "brownfoxjumps"),
        [(3, "bro\nwn fox │\njumps".into())]
    );
    assert!(found(&file, "jumpsover").is_empty());
}

#[test]
fn a_search_gives_what_was_asked_for_and_ends_when_it_is_told_to() {
    let file = file((0..1000).map(|seq| line(seq, "needle", false)).collect());
    let query = some(Query::new("needle"));
    let seqs = |found: &Found| -> Vec<u64> { found.hits.iter().map(|hit| hit.rank.seq).collect() };
    let mut limits = Limits::new(7);
    let first = file.search(&query, &limits, &|| false);
    assert_eq!(seqs(&first), [999, 998, 997, 996, 995, 994, 993]);
    assert_eq!((first.more, first.exact, first.complete), (993, true, true));
    limits.below = first.hits.last().map(|hit| hit.rank);
    let next = file.search(&query, &limits, &|| false);
    assert_eq!((next.hits[0].rank.seq, next.more), (992, 986));
    let cancelled = file.search(&query, &Limits::new(7), &|| true);
    assert!(cancelled.hits.is_empty() && !cancelled.complete);
}

#[test]
fn a_long_line_is_shown_around_the_match() {
    let long = format!("{}夜の needle{}", "あ".repeat(400), "z".repeat(3000));
    let hits = all(&file(vec![line(1, &long, false)]), "needle").hits;
    let hit = some(hits.first());
    assert_eq!(&hit.text[hit.found.clone()], "needle");
    assert!(hit.cut == (true, true) && hit.text.len() <= SHOWN);
    assert!(hit.text.contains("夜の needlezzz"));
}

/// The same lines as an index file.
fn indexed(lines: &[Line]) -> IndexFile<Vec<u8>> {
    let mut builder = ok(Builder::new());
    for line in lines {
        ok(builder.push(Origin::Core, line));
    }
    ok(IndexFile::open(ok(builder.finish())))
}

#[test]
fn a_segment_and_an_index_file_say_the_same() {
    // Small words over a small alphabet, so that matches run into each other
    // and across lines.
    let mut state = 7_u64;
    let mut next = |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % below
    };
    let signs = ["a", "b", "ab ", "夜", "間 ", "Ａ", "│ ", "x"];
    let mut lines = Vec::new();
    for seq in 0..600 {
        let text: String = (0..next(9)).map(|_| signs[next(8) as usize]).collect();
        lines.push(line(seq, &text, next(3) == 0));
    }
    let (own, index) = (file(lines.clone()), indexed(&lines));
    let mut compared = 0;
    for round in 0..300 {
        let typed: String = (0..=next(4)).map(|_| signs[next(8) as usize]).collect();
        let Some(query) = Query::new(&typed) else {
            continue;
        };
        let limits = Limits::new(if round % 2 == 0 { 1000 } else { 5 });
        let ours = own.search(&query, &limits, &|| false);
        let theirs = ok(index.search(&query.index, &limits, || false));
        let plain = |found: &Found| -> Vec<_> {
            let hits = found.hits.iter().cloned();
            hits.map(|hit| (hit.place(), hit.text, hit.found, hit.cut, hit.until))
                .collect()
        };
        assert_eq!(plain(&ours), plain(&theirs), "{typed:?}");
        compared += ours.hits.len();
    }
    assert!(compared > 1000, "{compared}");
}

#[test]
fn a_segment_tells_its_lines_and_not_those_of_the_one_before() {
    let made = record(HOST, uid(1), Moment(1_000_000), 2000, 5, &lines("some", 10));
    let segment = ok(Segment::decode(&made[1].bytes));
    let alone = Lines::of(&segment, false);
    let follows = Text::Lines(Lines::of(&segment, true));
    assert_eq!(found(&alone, "some line").len(), 10);
    let (from, to) = (Moment(0), Moment(u64::MAX));
    let texts: Vec<String> = ok(follows.lines(uid(1), from, to))
        .into_iter()
        .map(|line| line.text)
        .collect();
    assert_eq!(texts, &lines("some", 10)[5..]);
    assert!(ok(follows.lines(uid(2), from, to)).is_empty());
    assert!(follows.weight() > 100 && follows.line_count(uid(1)) == 5);
}
