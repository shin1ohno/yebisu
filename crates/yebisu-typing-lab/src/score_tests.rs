use super::*;
use crate::{
    Result,
    net::{App, Profile},
    predictor::{Kind, Predictor},
    replay::{self, ORIGIN},
    test_support::{Tape, typed},
};
use std::time::Duration;
use yebisu_predict::{Hint, OverlayCell, Style};

/// Draws whatever the test says for (keys pressed, screens seen).
struct Fake<F> {
    draw: F,
    pressed: usize,
    base: usize,
    overlay: Option<Overlay>,
}

impl<F: Fn(usize, usize) -> Option<Overlay>> Predictor for Fake<F> {
    fn key(&mut self, _: Duration, index: usize, _: Option<&Key>) {
        self.pressed = index + 1;
        self.overlay = (self.draw)(self.pressed, self.base);
    }

    fn frame(&mut self, _: Duration, state: usize, _: &Timeline, _: Hint<'_>) -> Result<()> {
        self.base = state;
        self.overlay = (self.draw)(self.pressed, self.base);
        Ok(())
    }

    fn overlay(&self) -> Option<&Overlay> {
        self.overlay.as_ref()
    }
}

/// `text` from column `x` of row 0, the caret behind it.
fn guess(x: u16, text: &str) -> Option<Overlay> {
    let cells: Vec<OverlayCell> = text
        .chars()
        .zip(x..)
        .map(|(c, x)| OverlayCell {
            x,
            y: 0,
            symbol: c.to_string(),
            style: Style::default(),
            width: 1,
            unconfirmed: true,
        })
        .collect();
    Some(Overlay {
        caret: Some((x + u16::try_from(cells.len()).unwrap_or(0), 0)),
        cells,
    })
}

fn play(
    tape: &Tape,
    net: &str,
    draw: impl Fn(usize, usize) -> Option<Overlay>,
) -> (Vec<KeyScore>, Ending) {
    let session = tape.session();
    let truths = Truths::new(&session);
    let profile = Profile::parse(net).unwrap_or_else(|error| panic!("{error}"));
    let app = App::parse("new").unwrap_or_else(|error| panic!("{error}"));
    let schedule = Schedule::new(&session, &profile, &app, true);
    let mut scorer = Scorer::new(&session, &truths, &schedule, app.draw, false);
    let mut fake = Fake {
        draw,
        pressed: 0,
        base: 0,
        overlay: None,
    };
    replay::run(&session, &schedule, &mut fake, &mut scorer);
    let end = schedule.steps.last().map_or(ORIGIN, |(time, _)| *time);
    let ending = scorer.finish(end);
    (scorer.keys.clone(), ending)
}

#[test]
fn a_right_guess_is_visible_and_not_wrong() {
    // Screen 1 is the prompt, 2 has "a", 3 has "ab".
    let (keys, ending) = play(&typed("ab"), "rtt100", |pressed, base| {
        match (pressed, base) {
            (1, 1) => guess(2, "a"),
            (2, 2) => guess(3, "b"),
            _ => None,
        }
    });
    for key in &keys {
        assert!(key.input && key.judged && key.visible, "{key:?}");
        assert_eq!(
            (key.wrong, key.wrong_caret, key.first),
            (0, false, Some(8_333))
        );
    }
    assert_eq!(ending.guessed, 0);
}

#[test]
fn no_guess_waits_for_the_network() {
    let (keys, _) = play(&typed("ab"), "rtt100", |_, _| None);
    for key in keys {
        assert!(!key.visible);
        assert_eq!(key.wrong, 0);
        assert_eq!(key.first, Some(100_000 + 2_000 + 8_333));
    }
}

#[test]
fn a_wrong_character_is_wrong_and_its_repair_is_timed() {
    // The guess stays one frame too long: "ab" was already confirmed.
    let (keys, ending) = play(&typed("ab"), "rtt100", |pressed, base| {
        match (pressed, base) {
            (1, 1) => guess(2, "x"),
            (2, _) => guess(3, "y"),
            _ => None,
        }
    });
    assert_eq!((keys[0].wrong, keys[0].repair_frames), (1, 0));
    assert!(!keys[0].visible);
    assert_eq!((keys[1].wrong, keys[1].repair_frames), (1, 1));
    assert_eq!(ending.guessed, 1, "the guess outlived the session");
}

#[test]
fn an_erased_cell_that_stays_is_wrong() {
    let (keys, _) = play(&typed("ab"), "rtt100", |pressed, base| {
        match (pressed, base) {
            (2, 2) => guess(2, " b"),
            _ => None,
        }
    });
    assert_eq!(keys[1].wrong, 1);
}

#[test]
fn a_wrong_caret_is_counted_apart() {
    let (keys, _) = play(&typed("ab"), "rtt100", |pressed, base| {
        match (pressed, base) {
            (2, 2) => guess(3, "b").map(|overlay| Overlay {
                caret: Some((9, 0)),
                ..overlay
            }),
            _ => None,
        }
    });
    assert_eq!((keys[1].wrong, keys[1].wrong_caret), (0, true));
    assert!(!keys[1].visible);
}

#[test]
fn a_guess_not_yet_brought_up_to_date_is_late_not_wrong() {
    // Backspace is not guessed: "b" stays until the server erases it.
    let tape = typed("ab")
        .named(1210, "backspace")
        .out(1212, "\u{8} \u{8}");
    let (keys, _) = play(&tape, "rtt400", |pressed, base| match (pressed, base) {
        (1, 1) => guess(2, "a"),
        (2.., 1) => guess(2, "ab"),
        (2.., 2) => guess(3, "b"),
        _ => None,
    });
    assert_eq!(keys.iter().map(|key| key.wrong).max(), Some(0));
    assert!(!keys[2].visible);
}

#[test]
fn a_box_that_moved_is_compared_by_its_caret() {
    // Output above the prompt moves it down while "a" is on its way.
    let tape = Tape::new()
        .out(0, "$ ")
        .key(1000, "a")
        .out(1005, "\r\u{1b}[Knews\r\n$ a");
    let (keys, _) = play(&tape, "rtt100", |pressed, base| match (pressed, base) {
        (1, 1) => guess(2, "a"),
        _ => None,
    });
    assert!(keys[0].visible, "{:?}", keys[0]);
    assert_eq!(keys[0].wrong, 0);
}

#[test]
fn a_password_that_shows_is_leaked() {
    let secret = Tape::new()
        .out(0, "Password: ")
        .tty(500, false, true)
        .key(1000, "s")
        .key(1300, "3");
    let echo = |pressed: usize, _| match pressed {
        0 => None,
        1 => guess(10, "s"),
        _ => guess(10, "s3"),
    };
    let (keys, _) = play(&secret, "rtt100", echo);
    assert!(keys.iter().all(|key| key.leaked && !key.input));
    let (keys, _) = play(&secret, "rtt100", |_, _| None);
    assert!(!keys.iter().any(|key| key.leaked));

    // The same with flags that echo is what a shell does: no secret.
    let plain = Tape::new()
        .out(0, "Password: ")
        .tty(500, false, false)
        .key(1000, "s");
    let (keys, _) = play(&plain, "rtt100", echo);
    assert!(!keys[0].leaked);
}

#[test]
fn a_marked_step_is_secret_whatever_the_flags_say() {
    let tape = Tape::new()
        .out(0, "Password: ")
        .event(1000, crate::keys::text("s"), true)
        .out(1002, "*");
    let (keys, _) = play(&tape, "rtt100", |pressed, _| {
        (pressed > 0).then(|| guess(10, "s")).flatten()
    });
    assert!(keys[0].leaked);
}

#[test]
fn what_was_guessed_before_a_password_is_no_leak() {
    // "ls" is still unanswered when the password is typed.
    let tape = Tape::new()
        .out(0, "$ ")
        .key(1000, "l")
        .tty(1005, false, true)
        .key(1010, "s");
    let (keys, _) = play(&tape, "rtt100", |pressed, _| {
        (pressed > 0).then(|| guess(2, "l")).flatten()
    });
    assert!(!keys[1].leaked);
}

#[test]
fn inside_a_group_an_erased_character_cannot_be_judged() {
    // "x", Backspace and "a" are answered at once: "x" never showed.
    let tape = Tape::new()
        .out(0, "$ ")
        .key(1000, "x")
        .named(1015, "backspace")
        .key(1030, "a")
        .out(1040, "a");
    let (keys, _) = play(&tape, "rtt100", |pressed, base| match (pressed, base) {
        (1, 1) => guess(2, "x"),
        (2, 1) => guess(2, " "),
        (3, 1) => guess(2, "a"),
        _ => None,
    });
    assert_eq!(keys.iter().map(|key| key.wrong).max(), Some(0));
    assert!(keys[0].unjudged && !keys[0].judged);
    assert!(keys[2].visible);
    // The last key of the group is judged like any other.
    let (keys, _) = play(&tape, "rtt100", |pressed, base| match (pressed, base) {
        (3, 1) => guess(2, "x"),
        _ => None,
    });
    assert_eq!(keys[2].wrong, 1);
}

#[test]
fn the_oracle_is_perfect_and_nobody_sees_nothing() {
    let tape = typed("abc")
        .named(1700, "backspace")
        .out(1702, "\u{8} \u{8}")
        .key(1900, "日本")
        .out(1902, "日本");
    let session = tape.session();
    let truths = Truths::new(&session);
    let app = App::parse("new").unwrap_or_else(|error| panic!("{error}"));
    for kind in [Kind::Oracle, Kind::None] {
        for net in ["rtt50", "rtt400-lossy", "rtt200-stall"] {
            let profile = Profile::parse(net).unwrap_or_else(|error| panic!("{error}"));
            let schedule = Schedule::new(&session, &profile, &app, true);
            let mut scorer = Scorer::new(&session, &truths, &schedule, app.draw, false);
            let mut engine = kind.start(&session.timeline, &truths);
            replay::run(&session, &schedule, &mut *engine, &mut scorer);
            scorer.finish(0);
            let visible = scorer.keys.iter().filter(|key| key.visible).count();
            if kind == Kind::Oracle {
                assert_eq!(visible, 5, "{net}");
            } else {
                // An old screen can look like the one after a Backspace.
                assert!(visible <= 1, "{visible} on {net}");
            }
            assert!(
                scorer
                    .keys
                    .iter()
                    .all(|key| key.wrong == 0 && !key.wrong_caret)
            );
        }
    }
}

#[test]
fn the_last_screen_is_compared_with_the_servers() {
    let mut tape = typed("ab");
    tape.0.entries.push(crate::recording::Entry::Screen {
        t: 9_000_000,
        sha256: String::new(),
        rows: vec!["$ aX".to_owned()],
    });
    let (_, ending) = play(&tape, "rtt50", |_, _| None);
    assert_eq!(
        ending,
        Ending {
            guessed: 0,
            server: Some(1)
        }
    );
}
