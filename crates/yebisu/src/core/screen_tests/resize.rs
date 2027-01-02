//! Issue 2141: a terminal with a full history is resized many times, as
//! after weeks of rotations, keyboards and splits. The pane's copy of the
//! screen (`Screen`, patched from the emulator's changes) must stay whole
//! after every resize. One column is left out: the emulator cannot hold a
//! wide character there, so `sizes` never asks for it (last tests).
use super::support::{saved, size};
use crate::core::screen::{LEAST_COLUMNS, Screen, sizes};
use sheprd_backend::{Size, SurfaceUpdate};
use sheprd_terminal::{Damage, Emulator, Scroll};

const HISTORY: usize = 1_000;
const ROUNDS: usize = 1_000;

/// A fixed sequence, so a failure repeats.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u16) -> u16 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) % u64::from(limit)) as u16
    }
}

fn line(number: usize) -> String {
    let text = match number % 4 {
        0 => "日本語のターミナル",
        1 => "👩🏽\u{200d}💻 e\u{301} ok",
        2 => "plain",
        _ => "",
    };
    // Every seventh line is wider than any size below, so it soft-wraps.
    let long = if number.is_multiple_of(7) {
        "界x".repeat(120)
    } else {
        String::new()
    };
    format!("{number:05} {text}{long}\r\n")
}

fn take(emulator: &mut Emulator, screen: &mut Screen) {
    screen.apply(match emulator.take_damage() {
        Damage::Full(frame) => SurfaceUpdate::Frame(frame),
        Damage::Rows { rows, cursor } => SurfaceUpdate::Rows { cursor, rows },
    });
}

#[test]
fn issue_2141_resizing_a_terminal_with_full_history_keeps_a_whole_screen() -> crate::Result<()> {
    let mut emulator = Emulator::new(Size::new(100, 30)?, HISTORY);
    let mut screen = Screen::default();
    for number in 0..5_000 {
        emulator.feed(line(number).as_bytes());
    }
    assert_eq!(
        emulator.scroll_metrics().history,
        HISTORY,
        "history is full"
    );
    take(&mut emulator, &mut screen);
    let mut random = Random(2141);
    let mut alternate = false;
    for round in 0..ROUNDS {
        let size = Size::new(LEAST_COLUMNS + random.below(239), random.below(80) + 1)?;
        emulator.resize(size);
        // Half the rounds publish between the resize and the new output, so
        // rows are patched into the resized screen too.
        if random.below(2) == 0 {
            take(&mut emulator, &mut screen);
        }
        match random.below(8) {
            0 => emulator.scroll(Scroll::Top),
            1 => emulator.scroll(Scroll::Bottom),
            _ => emulator.scroll(Scroll::Lines(i32::from(random.below(400)) - 200)),
        }
        if random.below(16) == 0 {
            alternate = !alternate;
            emulator.feed(if alternate {
                b"\x1b[?1049h"
            } else {
                b"\x1b[?1049l"
            });
        }
        emulator.feed(line(5_000 + round).as_bytes());
        take(&mut emulator, &mut screen);

        let Some(frame) = &screen.frame else {
            panic!("round {round}: no screen");
        };
        assert_eq!(
            (frame.width, frame.height),
            (size.cols(), size.rows()),
            "round {round}"
        );
        frame
            .validate()
            .unwrap_or_else(|error| panic!("round {round}, {size:?}: {error}"));
        if let Some(cursor) = &frame.cursor {
            assert!(
                cursor.x < frame.width && cursor.y < frame.height,
                "round {round}: cursor {cursor:?} is outside {size:?}"
            );
        }
        // Building a second frame is slow in a debug build: every fourth round.
        assert!(
            round % 4 != 0 || frame.cells == emulator.frame().cells,
            "round {round}: the pane's screen differs from the terminal's"
        );
    }
    assert!(emulator.scroll_metrics().history <= HISTORY);
    Ok(())
}

/// One column holds no wide character: the emulator then panics or never
/// ends. No window and no split asks for it.
#[test]
fn issue_2141_no_pane_is_ever_one_column_wide() -> crate::Result<()> {
    for (vertical, cols, rows) in [(false, 1, 10), (false, 3, 10), (false, 4, 2), (true, 1, 9)] {
        for sent in sizes(size(cols, rows)?, &saved(1, vertical)?, None)? {
            let Some(sent) = sent else { continue };
            assert!(sent.cols() >= LEAST_COLUMNS, "{cols}x{rows}: {sent:?}");
            let mut emulator = Emulator::new(size(80, 24)?, HISTORY);
            emulator.feed("ab界c\r\n".as_bytes());
            emulator.resize(sent);
            emulator.feed("界\r\n".as_bytes());
            assert_eq!(emulator.frame().width, sent.cols());
        }
    }
    for (width, cell) in [(0., 9.), (9., 9.), (17., 9.)] {
        let viewport = crate::terminal::viewport(width, 400., cell, 20.);
        assert_eq!(viewport.cols, LEAST_COLUMNS, "a window {width} pt wide");
    }
    Ok(())
}
