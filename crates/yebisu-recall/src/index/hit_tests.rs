use crate::{
    extract::Line,
    index::{
        Hit, IndexFile, Query,
        tests::{build, line, ok, search_all, some},
    },
    model::{Moment, Origin},
};

fn hits(lines: &[Line], typed: &str) -> Vec<Hit> {
    let lines: Vec<_> = lines
        .iter()
        .map(|line| (Origin::Core, line.clone()))
        .collect();
    let file = ok(IndexFile::open(build(&lines)));
    search_all(&file, &some(Query::new(typed))).hits
}

fn one(lines: &[Line], typed: &str) -> Hit {
    let mut hits = hits(lines, typed);
    assert_eq!(hits.len(), 1, "{typed}");
    some(hits.pop())
}

#[test]
fn a_hit_shows_the_original_with_the_match_in_it() {
    let shown = "  │ エラー: ﾊﾟﾈﾙ の Ｅｒｒｏｒ を か\u{3099}  │";
    let hit = one(&[line(1, 5, 3, shown, false)], "パネルのerrorをが");
    assert_eq!(hit.text, shown);
    assert_eq!(
        &hit.text[hit.found.clone()],
        "ﾊﾟﾈﾙ の Ｅｒｒｏｒ を か\u{3099}"
    );
    assert_eq!(
        (hit.place().at, hit.place().seq, hit.until),
        (Moment(5), 3, Moment(1_005))
    );
    assert_eq!((hit.origin, hit.cut), (Origin::Core, (false, false)));
}

#[test]
fn a_match_across_lines_has_the_latest_place_and_all_their_text() {
    let lines = [
        line(1, 50, 9, "before, the quick", true),
        line(1, 90, 2, "", true),
        line(1, 40, 8, "  brown", true),
        line(1, 45, 7, " fox jumps", true),
        line(1, 99, 7, "over", false),
    ];
    let hit = one(&lines, "quick brown fox");
    assert_eq!(hit.text, "before, the quick\n\n  brown\n fox jumps");
    assert_eq!(&hit.text[hit.found.clone()], "quick\n\n  brown\n fox");
    // The blank line in between has no part in it.
    assert_eq!(
        (hit.rank.at, hit.rank.seq, hit.rank.line),
        (Moment(50), 9, 3)
    );
    // All of it was there until the first of them went.
    assert_eq!(hit.until, Moment(1_040));
    // Gone before the last one came: seen at that moment at best.
    let lines = [line(1, 0, 0, "ab", true), line(1, 5_000, 1, "cd", false)];
    assert_eq!(one(&lines, "bc").until, Moment(5_000));
    // Nothing runs across the end of a text.
    let lines = [line(1, 0, 0, "ab", false), line(1, 5_000, 1, "cd", false)];
    assert!(hits(&lines, "bc").is_empty());
}

#[test]
fn a_line_is_one_hit_and_its_own_match_comes_first() {
    let lines = [
        line(1, 9, 0, "x aba", true),
        line(1, 2, 0, "ba ab aba", false),
    ];
    let hits = hits(&lines, "aba");
    let shown: Vec<_> = hits
        .iter()
        .map(|hit| (hit.text.as_str(), hit.found.clone()))
        .collect();
    // Folded, the second line is "baababa": it has the phrase by itself, so it
    // counts with its own place and not as running in.
    assert_eq!(shown, [("x aba", 2..5), ("ba ab aba", 3..7)]);
    assert_eq!(hits[1].rank.at, Moment(2));
}

#[test]
fn a_hit_is_never_long() {
    let long = format!("{}針{}", "検索".repeat(400), "ab ".repeat(400));
    let hit = one(&[line(1, 0, 0, &long, false)], "針");
    assert_eq!(
        (&hit.text[hit.found.clone()], hit.cut),
        ("針", (true, true))
    );
    assert!(hit.text.len() <= 640 && hit.found.start >= 157 && hit.found.start <= 162);
    // A long match shows its start.
    let typed = "ab".repeat(400);
    let hit = one(&[line(1, 0, 0, &long, false)], &typed);
    assert!(hit.text.len() <= 640 && hit.found.end == hit.text.len() && hit.cut == (true, true));
    // So does one across many lines.
    let lines: Vec<Line> = (0..50)
        .map(|at| line(1, at, at, "0123456789 abcdefghij", true))
        .collect();
    let typed = "0123456789abcdefghij".repeat(45);
    let found = hits(&lines, &typed);
    assert_eq!(found.len(), 6);
    for hit in found {
        assert!(hit.text.len() <= 640 && hit.found.end == hit.text.len() && hit.cut.1);
        assert_eq!((hit.found.start, hit.rank.seq), (0, hit.rank.line));
    }
    // And one in which a line of nothing but frames stands.
    let frame = "─".repeat(2_000);
    let lines = [
        line(1, 0, 0, "ab", true),
        line(1, 0, 0, &frame, true),
        line(1, 0, 0, "cd", true),
    ];
    let hit = one(&lines, "bc");
    assert!(hit.text.len() <= 640 && hit.found == (1..hit.text.len()));
}

#[test]
fn signs_are_compared_around_the_match() {
    let agrees = |shown: &str, typed: &str| one(&[line(1, 0, 0, shown, false)], typed).rank.agrees;
    assert!(agrees("cat a > b", "a > b") && agrees("cat a>b", "a > b"));
    assert!(!agrees("cat a b", "a > b") && !agrees("cat a | b", "a > b"));
    assert!(agrees("ls | head", "| head") && agrees("ls | head", "ls |"));
    assert!(!agrees("ls head |", "| head") && !agrees("| ls head", "ls |"));
    assert!(agrees("ls head", "head") && agrees("ls ｜ head", "| head"));
    // The match with the signs is the one that is shown.
    let hit = one(&[line(1, 0, 0, "a b, a > b, a | b", false)], "a > b");
    assert_eq!((hit.found, hit.rank.agrees), (5..10, true));
    // They may be at the edge of a row.
    let lines = [line(1, 0, 0, "cat a >", true), line(1, 0, 0, "b", false)];
    assert!(one(&lines, "a > b").rank.agrees && !one(&lines, "a | b").rank.agrees);
    // One that runs in with its signs beats one that is whole without.
    let lines = [line(1, 0, 0, "ab >", true), line(1, 0, 0, "ab ab", false)];
    let found = hits(&lines, "b > ab");
    assert_eq!(
        (found[0].text.as_str(), found[0].rank.agrees),
        ("ab >\nab ab", true)
    );
}
