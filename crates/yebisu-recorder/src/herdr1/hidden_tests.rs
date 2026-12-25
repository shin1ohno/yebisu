use super::*;
use crate::herdr1::{
    history::{New, TOP, rows_new},
    ledger::marks,
};

const COLS: u16 = 10;

/// A snapshot whose last three lines are its screen.
fn snapshot(lines: &[&str]) -> Snapshot {
    let above = lines.len().saturating_sub(3);
    Snapshot {
        base: above as u64,
        cols: COLS,
        rows: 3,
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        above,
        open: 0,
        cut: false,
        whole: true,
        depth: 0,
        screen: lines[above..]
            .iter()
            .map(|line| Row::plain(line, false))
            .collect(),
        owners: (above..lines.len()).collect(),
    }
}

fn hidden(lines: &[&str], public: &[&str]) -> Hidden {
    let snapshot = snapshot(lines);
    let public = public.iter().map(|line| mark(line)).collect();
    Hidden::all(
        &snapshot,
        &marks(&snapshot.lines),
        &public,
        &Hidden::default(),
    )
}

fn shown(hidden: &Hidden, lines: &[&str], first: usize) -> Vec<String> {
    let snapshot = snapshot(lines);
    let mut rows = rows_new(&snapshot, &New::After(TOP));
    hidden.veil(&snapshot, first, &mut rows);
    rows.iter().map(|placed| placed.row.text()).collect()
}

#[test]
fn hidden_lines_are_veiled_where_they_stand() {
    let was = ["open", "secret", "a", "b", "$"];
    let hidden = hidden(&was, &["open"]);
    let now = ["open", "secret", "a", "b", "$ ls", "secret", "file"];
    assert_eq!(
        shown(&hidden, &now, 0),
        ["open", VEIL, VEIL, VEIL, "  ls", "secret", "file"],
        "the same word later is another line"
    );
    // Read from the third line on.
    assert_eq!(shown(&hidden, &now[2..], 2)[..2], [VEIL, VEIL]);
    assert!(hidden.reaches_below(4) && !hidden.reaches_below(5));
}

#[test]
fn every_row_of_a_long_line_is_veiled() {
    let long = "secret words that take three rows";
    let hidden = hidden(&["x", long, "y", "z"], &["x", "y", "z"]);
    let rows = shown(&hidden, &["x", long, "y", "z", "w"], 0);
    assert_eq!(rows, ["x", VEIL, VEIL, VEIL, VEIL, "y", "z", "w"]);
}

#[test]
fn hidden_lines_follow_their_history() {
    let was = ["one", "two", "three", "four", "five"];
    let up = hidden(&was, &["one"]).moved_up(2);
    assert_eq!(shown(&up, &["three", "four", "five", "six"], 0)[3], "six");
    assert_eq!(shown(&up, &["three", "four", "five", "six"], 0)[0], VEIL);
    let drawn = ["new", "two", "between", "five"];
    let again = hidden(&was, &["one"]).found_in(&marks(&snapshot(&drawn).lines));
    assert_eq!(shown(&again, &drawn, 0), ["new", VEIL, "between", VEIL]);
}

#[test]
fn hidden_lines_stay_hidden_where_a_program_draws_again() {
    let was = ["open", "one", "two", "$"];
    let hidden = hidden(&was, &["open"]);
    let seen = |lines: usize, shown: &[&str]| Seen {
        from: 1,
        lines,
        shown: shown.iter().map(|line| mark(line)).collect(),
    };
    let follow = |hidden: &Hidden, now: &[&str], seen: &Seen| {
        let moved = hidden.follow(&snapshot(now), 0, seen);
        shown(moved.as_ref().unwrap_or(hidden), now, 0)
    };
    // Nothing moved: the same words below are new.
    let now = ["open", "one", "two", "$ ls", "two"];
    assert!(
        hidden
            .follow(&snapshot(&now), 0, &seen(4, &["open"]))
            .is_none()
    );
    // Something came between them.
    let now = ["open", "more", "one", "two", "$ ls"];
    let rows = follow(&hidden, &now, &seen(4, &["open"]));
    assert_eq!(rows, ["open", "more", VEIL, VEIL, "  ls"]);
    // A dialog stood in their place for a while.
    let now = ["open", "sure?"];
    let gone = hidden.follow(&snapshot(&now), 0, &seen(4, &["open"]));
    let gone = gone.unwrap_or_else(|| panic!("they are gone"));
    assert_eq!(shown(&gone, &now, 0), ["open", "sure?"]);
    let now = ["open", "one", "two", "two"];
    let rows = follow(&gone, &now, &seen(3, &["open", "sure?"]));
    assert_eq!(rows, ["open", VEIL, VEIL, "two"], "the last is below them");
    // A new line with the same words was recorded: it stays.
    let rows = follow(&gone, &now, &seen(4, &["open", "two"]));
    assert_eq!(rows, ["open", VEIL, "two", "two"]);
    // On another screen a place says nothing.
    let now = ["dialog", "two", "one"];
    let anywhere = hidden.anywhere(&snapshot(&now));
    assert_eq!(shown(&anywhere, &now, 0), ["dialog", VEIL, VEIL]);
}

#[test]
fn a_veil_is_blank_and_known_again() {
    assert!(VEIL.chars().all(char::is_whitespace));
    let rows: Vec<String> = ["open", VEIL, "a", VEIL, "b"]
        .iter()
        .map(|row| (*row).to_owned())
        .collect();
    assert_eq!(after_veil(&rows), Some(&rows[4..]));
    assert_eq!(after_veil(&rows[..1]), None);
}
