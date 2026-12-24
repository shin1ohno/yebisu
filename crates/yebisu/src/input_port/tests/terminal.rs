//! Keys, text and compositions at the terminal.
use super::support::terminal;
use gpui::TestAppContext;

#[gpui::test]
fn every_way_to_type_reaches_the_terminal_once_and_in_order(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.press("a"); // a hardware key
    desk.insert("b"); // the software keyboard
    desk.mark("か");
    desk.mark("かな");
    desk.insert("仮名"); // the input source commits
    desk.press("enter");
    desk.press("ctrl-c");
    desk.press("up");
    desk.press("'"); // a key a layout may hold back
    assert_eq!(
        desk.received(),
        ["a", "b", "仮名", "Enter", "ctrl-c", "Up", "'"].map(|e| format!("w1:p1:{e}"))
    );
    assert_eq!(desk.notice(), None);
}

#[gpui::test]
fn a_held_key_repeats_and_only_its_own_release_ends_it(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.down("x");
    desk.held("x");
    desk.held("x");
    desk.up("x");
    desk.down("left");
    desk.held("left");
    desk.up("left");
    assert_eq!(
        desk.received(),
        ["x", "x", "x", "Left", "Left~"].map(|e| format!("w1:p1:{e}"))
    );
}

#[gpui::test]
fn typing_needs_no_tap_after_settings(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("にほ");
    desk.press("cmd-,");
    desk.press("q"); // for no place
    desk.press("escape");
    // UIKit says the end of the composition once more, late.
    desk.insert("にほ");
    desk.press("a");
    desk.mark("ん");
    desk.insert("ん");
    assert_eq!(
        desk.received(),
        ["にほ", "a", "ん"].map(|e| format!("w1:p1:{e}"))
    );
}
