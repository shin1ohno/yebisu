use super::*;
use crate::herdr1::row::Row;

/// A snapshot whose last three lines are its screen.
fn snapshot(lines: &[String]) -> Snapshot {
    let above = lines.len() - 3;
    Snapshot {
        base: above as u64,
        cols: 80,
        rows: 3,
        lines: lines.to_vec(),
        above,
        open: 0,
        cut: false,
        whole: true,
        depth: above as u64,
        screen: lines[above..]
            .iter()
            .map(|line| Row::plain(line, false))
            .collect(),
        owners: (above..lines.len()).collect(),
    }
}

fn numbers(from: usize, to: usize) -> Vec<String> {
    (from..to).map(|n| format!("line {n}")).collect()
}

fn ledger(lines: &[String]) -> Ledger {
    let snapshot = snapshot(lines);
    Ledger::of(&snapshot, &marks(&snapshot.lines))
}

fn meet(ledger: &Ledger, lines: &[String], may_drop: bool) -> Met {
    let snapshot = snapshot(lines);
    ledger.meet(&snapshot, &marks(&snapshot.lines), may_drop)
}

fn at(line: usize) -> Place {
    Place { line, skip: 0 }
}

#[test]
fn a_history_that_grew_goes_on() {
    let known = ledger(&numbers(0, 20));
    assert_eq!(known.len(), 17);
    assert_eq!(meet(&known, &numbers(0, 40), false), Met::Goes(at(17)));
    assert_eq!(meet(&known, &numbers(0, 40), true), Met::Goes(at(17)));
    // Blanks are not words, and lines pulled back to the screen are the same.
    let mut spaced = numbers(0, 18);
    spaced[3] = "line  3   ".to_owned();
    assert_eq!(meet(&known, &spaced, false), Met::Goes(at(17)));
}

#[test]
fn only_a_long_history_may_have_lost_its_start() {
    let known = ledger(&numbers(0, 100));
    let mut later = numbers(30, 140);
    // The first line there is lost its beginning.
    later[0] = "30".to_owned();
    let dropped = Met::Dropped {
        place: at(67),
        gone: 30,
    };
    assert_eq!(meet(&known, &later, true), dropped);
    let fresh = std::iter::once(0).chain(67..107).collect();
    assert_eq!(meet(&known, &later, false), Met::Redrawn(fresh));
    assert_eq!(meet(&known, &numbers(500, 600), true), Met::Other);
}

#[test]
fn four_lines_are_no_proof() {
    let known = ledger(&numbers(0, 100));
    assert_eq!(meet(&known, &numbers(92, 200), true), Met::Other);
    let five = Met::Dropped {
        place: at(6),
        gone: 91,
    };
    assert_eq!(meet(&known, &numbers(91, 200), true), five);
}

#[test]
fn lines_that_are_all_alike_are_a_guess() {
    let known = ledger(&vec!["y".to_owned(); 300]);
    let met = meet(&known, &vec!["y".to_owned(); 303], true);
    assert_eq!(
        met,
        Met::Perhaps {
            place: at(297),
            gone: 0
        }
    );
    let met = meet(&known, &vec!["y".to_owned(); 200], true);
    assert!(matches!(met, Met::Begins | Met::Perhaps { .. }), "{met:?}");
}

#[test]
fn a_beginning_is_not_the_whole() {
    let known = ledger(&numbers(0, 100));
    assert_eq!(meet(&known, &numbers(0, 50), false), Met::Begins);
    let mut other = numbers(0, 50);
    other[10] = "another".to_owned();
    assert_eq!(meet(&known, &other, false), Met::Redrawn(vec![10]));
}

#[test]
fn new_lines_among_old_ones_are_named_once() {
    let known = ledger(&numbers(0, 100));
    let mut drawn = numbers(0, 100);
    drawn.splice(
        20..20,
        ["new".to_owned(), String::new(), "line 5".to_owned()],
    );
    // One `line 5` is known, the second is not; a blank follows its line.
    assert_eq!(meet(&known, &drawn, false), Met::Redrawn(vec![20, 21, 22]));
    // Hardly anything in common: it is another one.
    let mut other = numbers(500, 600);
    other.extend(numbers(0, 20));
    assert_eq!(meet(&known, &other, false), Met::Other);
}

#[test]
fn a_line_partly_above_the_screen_has_to_go_on() {
    let mut lines = numbers(0, 20);
    lines[17] = "abcdefghij and on".to_owned();
    let mut half = snapshot(&lines);
    half.open = 10;
    let known = Ledger::of(&half, &marks(&half.lines));
    let place = Place { line: 17, skip: 10 };
    lines.extend(numbers(30, 40));
    assert_eq!(meet(&known, &lines, false), Met::Goes(place));
    lines[17] = "something else".to_owned();
    assert_ne!(meet(&known, &lines, false), Met::Goes(place));
}

#[test]
fn a_ledger_grows_by_parts() {
    let whole = ledger(&numbers(0, 60));
    let mut grown = ledger(&numbers(0, 20));
    let part = snapshot(&numbers(10, 60));
    grown.append(Ledger::after_lines(&part, 7));
    assert_eq!(grown, whole);
}

#[test]
fn a_long_search_ends() {
    // The same few lines again and again, and never quite.
    let block = |n: usize| ["a", "a", "b", "a", "a", "a"][n % 6].to_owned();
    let known = ledger(&(0..40_000).map(block).collect::<Vec<_>>());
    let mut other: Vec<String> = (1..40_000).map(block).collect();
    other[39_000] = "x".to_owned();
    let started = std::time::Instant::now();
    let _ = meet(&known, &other, true);
    assert!(started.elapsed().as_secs() < 10);
}
