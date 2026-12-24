//! Typing goes on by itself after a surface closed or the terminal changed:
//! no tap, no key that has to come first, nothing asked for only once.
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
    arrives("F24", 0, &["A:k"]);
}

#[test]
fn f32_closing_settings_needs_no_key_and_no_tap() {
    arrives("F32", 0, &["A:k"]);
}

#[test]
fn f49_the_answer_to_a_switch_sends_what_waited() {
    arrives("F49", 0, &["B:k", "B:a"]);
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
