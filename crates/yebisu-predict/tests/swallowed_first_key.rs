//! A first key that never shows, and a later key with the same letter.
//!
//! Seen on the typing page: `ls -l` and Enter typed while the shell was still
//! starting. The kernel echoed `s -l`, without the first `l`. The engine took
//! the `l` at the end for the echo of the first key, and drew the other four
//! keys once more behind it: `s -ls -l`.
//!
//! `echoed` (draw.rs) asks for the most pending keys that stand right before
//! the caret. All five do not (`ls -l` against `s -l`), so it goes down to one
//! key, whose letter stands there. The keys after it, already on the screen,
//! stay pending and are drawn behind the caret.
//!
//! What tells the two apart: the caret moved by four columns in its row since
//! the first key was sent, and one letter explains only one of them. (`aa`
//! typed, `a` shown, is different: that may well be the first key.)
//!
//! Uses only the public API: copy to crates/yebisu-predict/tests/.

use std::time::Duration;
use yebisu_predict::{Cell, Cursor, Engine, Hint, Key, Result, Screen, Style};

const COLS: u16 = 40;
/// From a key to its echo on the user's screen.
const ROUND_TRIP: u64 = 225;

/// One row of plain ASCII with the cursor behind it.
struct Row<'a>(&'a str);

impl Screen for Row<'_> {
    fn size(&self) -> (u16, u16) {
        (COLS, 3)
    }

    fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>> {
        let at = usize::from(x);
        let symbol = if y == 0 { self.0.get(at..=at) } else { None };
        (x < COLS && y < 3).then_some(Cell {
            symbol: symbol.unwrap_or(" "),
            style: Style::default(),
            spacer: false,
        })
    }

    fn cursor(&self) -> Option<Cursor> {
        Some(Cursor {
            x: u16::try_from(self.0.len()).ok()?,
            y: 0,
            visible: true,
            shape: 0,
        })
    }
}

/// Types `text` a letter every 60 ms into an empty screen. Each letter but the
/// first comes back, after a round trip. Returns, for every screen, what the
/// user saw in row 0: the server's text with the guess over it.
fn typed_with_the_first_key_lost(text: &str) -> Result<Vec<(String, String)>> {
    let ms = Duration::from_millis;
    let mut engine = Engine::new();
    engine.frame(ms(0), &Row(""), Hint::default())?;
    // Keys and echoes in time order: (when, the letter's index, an echo?).
    let mut events: Vec<(u64, usize, bool)> = Vec::new();
    for index in 0..text.len() {
        let pressed = 400 + 60 * index as u64;
        events.push((pressed, index, false));
        if index > 0 {
            events.push((pressed + ROUND_TRIP, index, true));
        }
    }
    events.sort_unstable();

    let mut seen = Vec::new();
    for (at, index, echo) in events {
        engine.tick(ms(at));
        if !echo {
            let letter = text.get(index..=index).unwrap_or_default();
            engine.key(ms(at), &Key::Text(letter.to_owned()));
            continue;
        }
        let server = text.get(1..=index).unwrap_or_default();
        engine.frame(ms(at), &Row(server), Hint::default())?;
        let mut shown: Vec<char> = format!("{server:<width$}", width = usize::from(COLS))
            .chars()
            .collect();
        for cell in engine.overlay().iter().flat_map(|overlay| &overlay.cells) {
            if let (0, Some(slot), Some(symbol)) = (
                cell.y,
                shown.get_mut(usize::from(cell.x)),
                cell.symbol.chars().next(),
            ) {
                *slot = symbol;
            }
        }
        let shown: String = shown.into_iter().collect();
        seen.push((server.to_owned(), shown.trim_end().to_owned()));
    }
    Ok(seen)
}

/// Every screen must be the server's text, with at most the keys behind it
/// that the server has not shown yet.
fn assert_nothing_twice(text: &str) -> Result<()> {
    for (server, shown) in typed_with_the_first_key_lost(text)? {
        // `shown` has no blanks at its end.
        let most = text.get(1..).unwrap_or_default();
        assert!(
            most.starts_with(&shown) && shown.len() >= server.trim_end().len(),
            "{text:?} typed, the server shows {server:?}, the user sees {shown:?}"
        );
    }
    Ok(())
}

#[test]
fn a_late_letter_is_not_the_echo_of_a_lost_one() -> Result<()> {
    // The page's own case: the last `l` stands for the first.
    assert_nothing_twice("ls -l")
}

#[test]
fn the_shortest_case_of_a_repeated_letter() -> Result<()> {
    // `abca` against `bca`: the user sees `bcabca`.
    assert_nothing_twice("abca")
}

#[test]
fn a_lost_first_key_alone_does_no_harm() -> Result<()> {
    // No letter comes twice: this passes before the fix, too.
    assert_nothing_twice("abc")
}
