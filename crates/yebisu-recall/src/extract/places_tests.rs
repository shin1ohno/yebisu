//! The place of a line opens a screen that shows it, and a fresh drawing of what
//! was there before is no news.

use super::play::{Play, START};
use crate::model::{Event, PaintReason};

const SENTENCE: &str = "The size follows links into a ring and never comes back";

/// A sentence, and the two rows that it has beside a panel.
fn beside_a_panel(below: &str) -> String {
    let (first, second) = SENTENCE.split_at(28);
    let text = ["What I found:", "", first, second, "", below, "", "", ""];
    let rows = text.iter().enumerate();
    rows.map(|(row, text)| format!("\x1b[{};1H\x1b[K{text:<29}\u{2502} file {row}.rs", row + 1))
        .collect()
}

fn attached_again(screen: &str) -> Event {
    Event::Paint {
        reason: PaintReason::AttachedAgain,
        bytes: format!("\x1b[?1049h{}", &screen[..screen.len() / 2]).into_bytes(),
    }
}

/// The sentence stood in one row, then in two beside a panel. The newest place of
/// its first row has the panel behind it, and not the second one.
#[test]
fn a_fresh_drawing_of_a_sentence_beside_a_panel_is_not_new() {
    let mut play = Play::new(60, 9);
    play.show("\x1b[?1049h", 10);
    play.show(format!("\x1b[1;1HWhat I found:\x1b[3;1H{SENTENCE}"), 5_000);
    let screen = beside_a_panel("Next step");
    play.show(&screen, 60_000);
    let again = play.now - START;
    let rest = screen[screen.len() / 2..].to_owned();
    play.event(attached_again(&screen), 0).show(rest, 60_000);
    assert!(play.finds(SENTENCE));
    let lines = play.end().iter();
    let new: Vec<_> = lines
        .filter(|line| line.place.at.0 - START >= again)
        .collect();
    assert!(new.is_empty(), "{new:#?}");
    assert_eq!(play.hidden(), []);
}

/// What two panes say is read one after the other, and that stays so when nothing
/// changed for long and the screen is drawn once more.
#[test]
fn panes_stay_panes_over_a_long_pause() {
    let rows = |from: usize| -> String {
        let row = |row: usize| {
            let at = row + 1;
            format!(
                "\x1b[{at};1H\x1b[Kleft {:<20}\u{2502} right {row}",
                row + from
            )
        };
        (0..12).map(row).collect()
    };
    let mut play = Play::new(60, 12);
    play.show("\x1b[?1049h", 10);
    for from in 0..5 {
        play.show(rows(from), 2_000);
    }
    play.show("\x1b[1;1H", 600_000);
    let (screen, again) = (rows(4), play.now - START);
    let rest = screen[screen.len() / 2..].to_owned();
    play.event(attached_again(&screen), 0).show(rest, 60_000);
    let new = play.end().iter();
    assert_eq!(
        new.filter(|line| line.place.at.0 - START >= again).count(),
        0
    );
}

/// A row that was wiped by the output that drew it, and stands a moment later: its
/// place is where it stands, and it is there once.
#[test]
fn a_row_that_flashed_has_the_place_where_it_stands() {
    for full_screen in ["", "\x1b[?1049h"] {
        // Before the row is handed out, and after that.
        for (pause, is_out) in [(30, false), (120_000, true)] {
            let mut play = Play::new(60, 9);
            play.show(format!("{full_screen}one\r\n"), 2_000);
            play.show("\x1b[2J\x1b[H7 tests pass\r\n\x1b[2J\x1b[Htwo\r\n", pause);
            if is_out {
                play.publish();
            }
            let stands = play.now - START;
            play.show("\x1b[2J\x1b[Hthree\r\n7 tests pass\r\n", 9_000);
            let spans = play.spans("7 tests pass");
            let last = (stands, stands + 9_000);
            assert_eq!(spans.last(), Some(&last), "{pause} {spans:?}");
            assert_eq!(spans.len(), 1 + usize::from(is_out), "{spans:?}");
            assert_eq!(play.hidden().len(), usize::from(is_out));
        }
    }
}

/// What passed just after a clear may pass once more, and waits for that. A search
/// finds it all the same when the program has gone quiet, without an end of it.
#[test]
fn rows_that_passed_after_a_clear_do_not_wait_for_ever() {
    let mut play = Play::new(60, 6);
    play.show("before\r\n", 2_000);
    play.show("\x1b[2J\x1b[Hstart\r\n", 30);
    let rows: String = (0..40).map(|row| format!("step {row} of it\r\n")).collect();
    play.show(rows, 60_000).publish();
    let found = |row: &usize| {
        let words = format!("step {row} of");
        play.lines.iter().any(|line| line.text.contains(&words))
    };
    assert_eq!((0..40).filter(found).count(), 40);
}

/// An update that is held back changes the screen only when it ends. What it drew
/// and wiped on the way stood in none of its pieces.
#[test]
fn a_row_of_an_update_has_the_place_of_its_end() {
    let mut play = Play::new(60, 9);
    play.show("\x1b[?1049h\x1b[HReady\r\n", 2_000);
    play.show("\x1b[?2026h\x1b[2J\x1b[H\r\n\r\n\r\nall is well\r\n\r\n", 0);
    play.show("\x1b[2J\x1b[H\r\nthe end\r\n", 0);
    play.show("\x1b[?2026l", 20);
    play.show("\x1b[H\x1b[2J\r\nall is well\r\n", 5_000);
    assert_eq!(play.spans("all is well").len(), 1);
    assert_eq!(play.hidden(), []);
}

/// A burst that comes in pieces at one moment is one state.
#[test]
fn pieces_of_one_moment_are_one_state() {
    let mut play = Play::new(60, 9);
    play.show("\x1b[?1049h\x1b[Hbegin\r\n", 2_000);
    for piece in [
        "\x1b[2J\x1b[Hhalf of it",
        "\x1b[2J\x1b[H",
        "the whole\r\n",
        "and more",
    ] {
        play.show(piece, 0);
    }
    play.now += 50;
    play.show("\x1b[9;1Hready", 4_000);
    assert_eq!(play.spans("the whole"), [(2_000, 6_050)]);
    assert_eq!(play.hidden(), []);
}

/// The core draws a taller screen: its first rows scrolled away long ago, and are
/// not said again.
#[test]
fn a_taller_screen_brings_no_old_rows_back() {
    let line = |number: usize| format!("step {number} is done\r\n");
    let mut play = Play::new(60, 6);
    for number in 0..40 {
        play.show(line(number), 1_000);
    }
    let drawn = |rows: std::ops::Range<usize>| Event::Paint {
        reason: PaintReason::AttachedAgain,
        bytes: rows.map(line).collect::<String>().into_bytes(),
    };
    play.event(drawn(35..40), 100);
    play.event(Event::Size { cols: 60, rows: 30 }, 0);
    play.event(drawn(11..40), 1_000);
    play.show(line(40), 5_000);
    for number in 0..=40 {
        let words = format!("step {number} is");
        assert_eq!(play.spans(&words).len(), 1, "{words}");
    }
}
