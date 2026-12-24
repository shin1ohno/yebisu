//! #1333: the settings file path field has the terminal's copy, cut and
//! paste keys (`input_tests/clipboard.rs` has the other fields).
use super::*;
use gpui::{ClipboardItem, VisualTestContext};

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui::test]
fn issue_1333_the_path_field_copies_cuts_and_pastes_with_command_keys(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| PathField::new(None, cx));
    cx.update(|window, cx| field.read(cx).focus.clone().focus(window, cx));
    cx.run_until_parked();
    cx.simulate_input("ab");
    cx.simulate_keystrokes("left");
    cx.write_to_clipboard(ClipboardItem::new_string("P".into()));
    cx.simulate_keystrokes("cmd-v cmd-a cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some("aPb"));
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    cx.simulate_keystrokes("cmd-a cmd-x");
    assert_eq!(clipboard(cx).as_deref(), Some("aPb"));
    assert_eq!(field.read_with(cx, |field, _| field.input.text.clone()), "");
}
