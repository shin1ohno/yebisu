use super::*;
use crate::test_support::Tape;

fn caret_of(output: &str) -> Option<Caret> {
    let session = Tape::new().out(1, output).session();
    session.timeline.states.last().and_then(|state| state.caret)
}

#[test]
fn the_visible_cursor_is_the_caret() {
    let caret = caret_of("ab\u{1b}[7mc\u{1b}[0mdef");
    assert_eq!(
        caret,
        Some(Caret {
            x: 6,
            y: 0,
            hardware: true
        })
    );
}

#[test]
fn a_reversed_cell_is_the_caret_when_the_cursor_is_hidden() {
    // A status bar in reverse video is a run, not a caret.
    let screen = "\u{1b}[?25l> hi\u{1b}[7m \u{1b}[0m\r\n\r\n\u{1b}[7m status \u{1b}[0m";
    assert_eq!(
        caret_of(screen),
        Some(Caret {
            x: 4,
            y: 0,
            hardware: false
        })
    );
    // A wide character is one glyph on two cells.
    assert_eq!(
        caret_of("\u{1b}[?25l> \u{1b}[7m日\u{1b}[0m本").map(|caret| caret.x),
        Some(2)
    );
    assert_eq!(caret_of("\u{1b}[?25lnothing"), None);
}

#[test]
fn of_two_reversed_cells_the_nearer_one_stays_the_caret() {
    let session = Tape::new()
        .out(1, "\u{1b}[?25l\u{1b}[2;5H\u{1b}[7m \u{1b}[0m\u{1b}[H")
        .out(9, "\u{1b}[5;1H\u{1b}[7mx\u{1b}[0m\u{1b}[H")
        .session();
    let carets: Vec<_> = session
        .timeline
        .states
        .iter()
        .filter_map(|state| state.caret)
        .map(|caret| (caret.x, caret.y))
        .collect();
    assert_eq!(carets, [(4, 1), (4, 1)]);
}

#[test]
fn suggestions_after_the_caret_do_not_count() {
    let line = |rest: &str| {
        let session = Tape::new()
            .out(1, &format!("$ gi\u{1b}7{rest}\u{1b}[0m\u{1b}8"))
            .session();
        let last = session.timeline.states.len() - 1;
        (session, last)
    };
    let same = |a: &str, b: &str| {
        // One session, so that both use the same symbols.
        let session = Tape::new()
            .out(1, &format!("$ gi\u{1b}7{a}\u{1b}[0m\u{1b}8"))
            .out(2, &format!("\u{1b}[K{b}\u{1b}[0m\u{1b}8"))
            .session();
        let states = &session.timeline.states;
        same_line(&states[states.len() - 2], &states[states.len() - 1])
    };
    let (session, last) = line("\u{1b}[2mt status");
    let caret_line = session.timeline.state(last).caret_line();
    assert!(caret_line.is_some_and(|line| line.is_suggestion(4) && !line.is_suggestion(2)));
    for grey in [
        "\u{1b}[2m",
        "\u{1b}[90m",
        "\u{1b}[38;5;240m",
        "\u{1b}[38;2;85;85;85m",
    ] {
        assert!(same(&format!("{grey}t status"), ""), "{grey:?}");
    }
    assert!(!same("t status", ""), "typed text after the caret counts");
    assert!(!same("\u{1b}[31mt", ""), "red is not a suggestion");
}

/// A caret in explicit colours, as `ESC [ 30;47 m` draws it.
const PAINTED: &str = "\u{1b}[30;47m \u{1b}[0m";

#[test]
fn a_caret_in_explicit_colours_is_found() {
    let at = |x, y| {
        Some(Caret {
            x,
            y,
            hardware: false,
        })
    };
    // Alone on the screen, wherever the hidden cursor is.
    assert_eq!(
        caret_of(&format!("\u{1b}[?25l> hi{PAINTED}\r\n\r\n")),
        at(4, 0)
    );
    // Beside another one, only the hidden cursor can tell.
    let two = format!("\u{1b}[?25l{PAINTED}\r\n> hi{PAINTED}");
    assert_eq!(caret_of(&two), None);
    assert_eq!(caret_of(&format!("{two}\u{8}")), at(4, 1));
    // Under the hidden cursor it wins over a reversed glyph elsewhere.
    let icon = format!("\u{1b}[?25l\u{1b}[7mx\u{1b}[0m\r\n> 日{PAINTED}\u{8}");
    assert_eq!(caret_of(&icon), at(4, 1));
    // A coloured run is a bar, not a caret.
    assert_eq!(caret_of("\u{1b}[?25l\u{1b}[47m bar \u{1b}[0m"), None);
}
