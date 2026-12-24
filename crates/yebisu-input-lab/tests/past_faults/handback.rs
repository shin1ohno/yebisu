//! Typing goes on by itself after a surface closed or the terminal changed:
//! no tap, no key that has to come first, nothing asked for only once.
use yebisu_input_lab::{
    app::{App, Surface},
    explore::{Group, Scope, explore},
    fresh::Fresh,
    sim::Event,
    step::Step,
    uikit::Timing,
};

use super::replay::arrives;

#[test]
fn f10_a_switch_ends_with_its_connection() {
    arrives("F10", 0, &["A:k"]);
}

#[test]
fn f10_another_terminal_does_not_end_this_one() {
    arrives("F10", 1, &["A:k"]);
}

#[test]
fn f18_closing_find_gives_the_terminal_its_cursor() {
    arrives("F18", 0, &["A:k"]);
}

#[test]
fn f24_a_wait_on_uikit_is_asked_for_again() {
    arrives("F24", 0, &["A:k", "A:b"]);
}

#[test]
fn f32_closing_settings_needs_no_key_and_no_tap() {
    arrives("F32", 0, &["A:k"]);
}

#[test]
fn f49_the_answer_to_a_switch_sends_what_waited() {
    arrives("F49", 0, &["B:k"]);
}

/// The window has room for the terminal only without the keyboard. Were the
/// keyboard to close, the terminal would be back and open it again, for ever.
#[test]
fn f52_a_small_window_keeps_the_keyboard() {
    let mut run = arrives("F52", 1, &[]);
    assert!(!run.resigned, "the software keyboard closed");
    assert_eq!(run.refused, ["input_refused_no_cursor"], "said aloud");
    let events = run.sim.apply(Step::HideKeyboard);
    assert!(run.sim.app.cursor().is_some(), "the terminal fits again");
    let sent = |event: &Event| matches!(event, Event::Arrived(..));
    assert!(!events.iter().any(sent), "sent later: {events:?}");
}

/// Every order of a software keyboard, surfaces and connections there.
#[test]
fn f52_no_order_makes_the_keyboard_come_and_go() {
    let scope = Scope {
        name: "small window".into(),
        app: App {
            hardware: false,
            tight: true,
            ..App::default()
        },
        timing: Timing::AtOnce,
        groups: vec![Group::Soft, Group::Compose, Group::Connection],
        surfaces: vec![Surface::Find, Surface::Settings],
        past_faults: false,
        limit: 60_000,
    };
    let found = explore::<Fresh>(&scope, 2);
    assert!(found.faults.is_empty(), "{:?}", found.faults);
    assert!(found.closed, "{} states", found.states);
}

#[test]
fn f55_the_terminal_has_its_cursor_before_its_frame() {
    arrives("F55", 1, &["A:k"]);
}

#[test]
fn f57_the_keyboard_stays_up_while_a_frame_is_on_its_way() {
    let run = arrives("F57", 0, &["A:k"]);
    assert!(!run.resigned, "the software keyboard closed");
}
