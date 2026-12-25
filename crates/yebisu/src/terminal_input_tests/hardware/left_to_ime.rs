//! Control-J given to the input method (#1128): the program and Herdr's keys
//! never see the press, nor the line break UIKit types when no input method
//! takes it. What an input method does with it is the device's to show.
use super::*;
use window::{bytes, commit, events, herdr1, herdr2, keystroke, lift, mark, press};

#[test]
fn issue_1128_control_j_is_left_and_other_keys_are_sent() {
    let mut input = ready();
    input.options.control_j_ime = true;
    let chord = key("ctrl-j", false);
    assert_eq!(input.key_down(&chord, false), None);
    assert_eq!(input.key_drop(&chord, false), None, "not a lost key");
    assert_eq!(input.commit("\n"), None, "the same press, typed by UIKit");
    let sent = input.commit("\n").map(|input| input.event);
    assert_eq!(
        sent,
        Some(ClientPaneInputEvent::TextCommit("\n".into())),
        "the next line break is the user's"
    );
    let sent = input.key_down(&key("ctrl-c", false), false);
    assert_eq!(
        code_and_modifiers(sent),
        (ClientKeyCode::Char('c'), CONTROL)
    );
    // A press the input method took leaves no fence behind.
    input.key_down(&chord, false);
    input.key_down(&key("ctrl-c", false), false);
    assert!(input.commit("\n").is_some());

    input.options.control_j_ime = false;
    let sent = input.key_down(&chord, false);
    assert_eq!(
        code_and_modifiers(sent),
        (ClientKeyCode::Char('j'), CONTROL)
    );
}

#[gpui::test]
fn issue_1128_the_press_passes_the_window_and_types_nothing(cx: &mut TestAppContext) {
    fn act(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) {
        view.update(cx, |this, _| {
            this.terminal.input.options.control_j_ime = true;
            this.actions.herdr_prefix = true;
            this.actions.host_keys.set_test_config(
                &this.terminal,
                "[keys]\nprefix = 'ctrl+a'\nnew_tab = 'ctrl+j'\n",
            );
        });
        // UIKit types the break when no input method takes the press.
        let chord = keystroke("ctrl-j", Some("\n"));
        assert!(!press(view, cx, chord.clone(), false), "taken by the app");
        lift(cx, chord);
        view.read_with(cx, |this, _| {
            assert!(!this.terminal.input.requires_gesture(), "typing stopped");
            assert!(this.actions.key_status.is_none());
        });
        // Then the input method is in kana, and its text arrives.
        mark(view, cx, "あ");
        commit(view, cx, "あ");
    }
    let (view, cx, receipts) = herdr1(cx, true);
    act(&view, cx);
    assert_eq!(events(&view, cx, &receipts), [window::text("あ")]);
    view.update(cx, |this, _| this.terminal.link.pause());

    let (view, cx, receipts) = herdr2(cx, false);
    act(&view, cx);
    assert_eq!(bytes(&view, cx, &receipts), "あ".as_bytes());
}
