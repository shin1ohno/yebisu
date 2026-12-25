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
    let sent = input.key_down(&key("ctrl-c", false), false);
    assert_eq!(
        code_and_modifiers(sent),
        (ClientKeyCode::Char('c'), CONTROL)
    );

    input.options.control_j_ime = false;
    let sent = input.key_down(&chord, false);
    assert_eq!(
        code_and_modifiers(sent),
        (ClientKeyCode::Char('j'), CONTROL)
    );
}

/// Return with no key of its own: the software keyboard's, or a line break
/// UIKit typed.
fn software_return(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) {
    let key = keystroke("enter", Some("\n"));
    press(view, cx, key.clone(), false);
    lift(cx, key);
}

/// An input method took Control-J: the Returns after it are the user's.
#[gpui::test]
fn issue_1128_a_return_after_the_press_is_not_lost(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    view.update(cx, |this, _| {
        this.terminal.input.options.control_j_ime = true
    });
    let chord = keystroke("ctrl-j", None);
    press(&view, cx, chord.clone(), false);
    lift(cx, chord.clone());
    // Dictation's line break is text.
    commit(&view, cx, "\n");
    software_return(&view, cx);
    press(&view, cx, chord.clone(), false);
    press(&view, cx, keystroke("shift-enter", None), false);
    lift(cx, chord);
    let enter =
        |modifiers| expected_key(ClientKeyCode::Enter, modifiers, ClientKeyKind::Press, false);
    assert_eq!(
        events(&view, cx, &receipts),
        [window::text("\n"), enter(0), enter(SHIFT)]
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
        // UIKit types a break when no input method takes the press, and
        // again while it is held. herdr-uikit makes a Return key of each
        // (its text_input/editing.rs `insert_text`, `tap_key`).
        let chord = keystroke("ctrl-j", None);
        assert!(!press(view, cx, chord.clone(), false), "taken by the app");
        for _ in 0..2 {
            software_return(view, cx);
        }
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

/// The app left the screen with Control-J down and never heard of its
/// release: the first Return after the way back is the user's.
#[gpui::test]
fn issue_2156_a_control_j_held_over_an_app_switch_takes_no_return(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    view.update(cx, |this, _| {
        this.terminal.input.options.control_j_ime = true
    });
    press(&view, cx, keystroke("ctrl-j", None), false);
    view.update(cx, |this, cx| this.end_unfinished_presses(cx));
    software_return(&view, cx);
    let enter = expected_key(ClientKeyCode::Enter, 0, ClientKeyKind::Press, false);
    assert_eq!(events(&view, cx, &receipts), [enter]);
}
