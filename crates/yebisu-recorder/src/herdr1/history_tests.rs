use super::*;

const COLS: u16 = 10;

/// A snapshot of these lines whose last ones are on a screen of three rows.
fn snapshot(lines: &[&str], above: usize) -> Snapshot {
    let lines: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    let mut screen: Vec<Row> = lines[above..]
        .iter()
        .map(|line| Row::plain(line, false))
        .collect();
    screen.resize(3, Row::default());
    Snapshot {
        base: lines[..above].iter().map(|line| height(line, COLS)).sum(),
        cols: COLS,
        rows: 3,
        lines,
        above,
        open: 0,
        cut: false,
        whole: true,
        depth: above as u64,
        screen,
    }
}

fn numbers(from: usize, to: usize) -> Vec<String> {
    (from..to).map(|n| format!("line {n}")).collect()
}

fn of(lines: &[String], above: usize) -> Snapshot {
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    snapshot(&lines, above)
}

fn text(rows: &[Row]) -> Vec<String> {
    rows.iter().map(Row::text).collect()
}

#[test]
fn what_follows_the_known_lines_is_new() {
    let tail = Tail::of(&of(&numbers(0, 20), 17));
    assert_eq!((tail.base(), tail.start()), (17, 0));
    let next = of(&numbers(0, 30), 27);
    let place = tail.in_place(&next).unwrap_or_else(|| panic!("in place"));
    assert_eq!(place, Place { line: 17, skip: 0 });
    assert_eq!(text(&rows_after(&next, place)), numbers(17, 30));
    assert_eq!(tail.search(&next), Found::One(place));
}

#[test]
fn only_the_last_rows_are_kept() {
    let tail = Tail::of(&of(&numbers(0, 1000), 997));
    assert_eq!((tail.base(), tail.start()), (997, 917));
    // Older lines were dropped: found by its lines, not by its place.
    let next = of(&numbers(900, 1100), 197);
    assert_eq!(tail.in_place(&next), None);
    assert_eq!(tail.search(&next), Found::One(Place { line: 97, skip: 0 }));
    // Only four of them are left, which could be any four.
    assert_eq!(tail.search(&of(&numbers(993, 1100), 104)), Found::Nowhere);
    assert_eq!(
        tail.search(&of(&numbers(992, 1100), 105)),
        Found::One(Place { line: 5, skip: 0 })
    );
}

#[test]
fn the_first_line_there_is_may_have_lost_its_start() {
    let tail = Tail::of(&of(&numbers(0, 40), 37));
    let mut lines = numbers(20, 60);
    lines[0] = "20".to_owned();
    assert_eq!(
        tail.search(&of(&lines, 37)),
        Found::One(Place { line: 17, skip: 0 })
    );
}

#[test]
fn a_block_that_occurs_again_is_not_the_known_one() {
    let block: Vec<String> = numbers(0, 8);
    let mut lines = numbers(100, 150);
    lines.extend(block.iter().cloned());
    let tail = Tail::of(&of(&[lines.clone(), numbers(200, 203)].concat(), 58));
    // The same eight lines come once more, after other ones.
    lines.extend(numbers(300, 310));
    lines.extend(block);
    lines.extend(numbers(400, 410));
    let next = of(&lines[10..], lines.len() - 13);
    assert_eq!(tail.search(&next), Found::One(Place { line: 48, skip: 0 }));
}

#[test]
fn equal_lines_prove_nothing() {
    let same = vec!["y".to_owned(); 300];
    let tail = Tail::of(&of(&same, 297));
    let mut dropped = of(&same[..250], 247);
    dropped.whole = true;
    assert!(matches!(tail.search(&dropped), Found::Several(_)));
}

#[test]
fn a_line_half_above_the_screen_goes_on() {
    let long = "0123456789abcdefghijklmno";
    let mut first = snapshot(&["one", long], 1);
    // The first of its three rows has left the screen.
    (first.base, first.open) = (2, 10);
    let tail = Tail::of(&first);
    assert_eq!(tail.start(), 0);
    let next = snapshot(&["one", long, "two", "three", "$"], 2);
    let place = tail.in_place(&next).unwrap_or_else(|| panic!("in place"));
    assert_eq!(place, Place { line: 1, skip: 10 });
    let rows = rows_after(&next, place);
    assert_eq!(text(&rows), ["abcdefghij", "klmno", "two", "three", "$"]);
    assert!(rows[0].wrapped && !rows[1].wrapped);
}

#[test]
fn lines_pulled_back_to_the_screen_are_not_history() {
    let tail = Tail::of(&of(&numbers(0, 20), 17));
    let higher = of(&numbers(0, 20), 10);
    let Found::One(place) = tail.search(&higher) else {
        panic!("found")
    };
    assert_eq!(rows_after(&higher, place).len(), 3, "the screen alone");
}
