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
        owners: (above..above + 3).collect(),
    }
}

/// The rows after a place, as they are written.
fn rows_after(snapshot: &Snapshot, place: Place) -> Vec<Row> {
    let rows = rows_new(snapshot, &New::After(place)).into_iter();
    rows.map(|placed| placed.row).collect()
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
}

#[test]
fn only_the_last_rows_are_kept() {
    let tail = Tail::of(&of(&numbers(0, 1000), 997));
    assert_eq!((tail.base(), tail.start()), (997, 917));
    assert_eq!(tail.whole_lines(), 80);
    // Older lines were dropped: they are not where they were.
    let next = of(&numbers(900, 1100), 197);
    assert_eq!(tail.in_place(&next), None);
}

#[test]
fn lines_that_are_all_alike_do_not_tell_their_place() {
    assert!(Tail::of(&of(&vec!["y".to_owned(); 300], 297)).is_alike());
    assert!(!Tail::of(&of(&numbers(0, 300), 297)).is_alike());
}

#[test]
fn new_lines_are_taken_from_where_they_stand() {
    let mut next = of(&numbers(0, 20), 17);
    let rows = rows_new(&next, &New::Lines(vec![2, 5]));
    let rows: Vec<Row> = rows.into_iter().map(|placed| placed.row).collect();
    assert_eq!(
        text(&rows),
        ["line 2", "line 5", "line 17", "line 18", "line 19"]
    );
    // A line that reaches the screen gives only its part above it.
    next.lines[17] = "0123456789abc".to_owned();
    next.open = 10;
    let rows = rows_new(&next, &New::Lines(vec![17]));
    assert_eq!(rows[0].row.text(), "0123456789");
    assert_eq!((rows[1].line, rows[1].before), (17, 10));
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
