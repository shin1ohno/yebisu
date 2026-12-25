//! #1403: a held Backspace keeps deleting. herdr-uikit's timer sends the
//! repeats (keys.rs `repeat_key`); this is what yebisu does with them.
use super::*;
use window::{commit, events, herdr1, herdr2, keystroke, lift, press, text};

#[gpui::test]
fn issue_1403_every_repeat_of_a_held_backspace_is_sent(cx: &mut TestAppContext) {
    for report_all in [false, true] {
        let (view, cx, receipts) = herdr1(cx, report_all);
        commit(&view, cx, "abcd");
        for held in [false, true, true, true] {
            assert!(press(&view, cx, keystroke("backspace", None), held));
        }
        lift(cx, keystroke("backspace", None));
        let sent = |kind| expected_key(ClientKeyCode::Backspace, 0, kind, report_all);
        let mut expected = vec![text("abcd"), sent(ClientKeyKind::Press)];
        expected.extend([(); 3].map(|()| sent(ClientKeyKind::Repeat)));
        if report_all {
            expected.push(sent(ClientKeyKind::Release));
        }
        assert_eq!(
            events(&view, cx, &receipts),
            expected,
            "report_all={report_all}"
        );
        view.update(cx, |this, _| this.terminal.link.pause());
    }
}

#[gpui::test]
fn issue_1403_a_held_backspace_deletes_each_character_on_herdr2(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr2(cx, false);
    commit(&view, cx, "abcd");
    for held in [false, true, true, true] {
        press(&view, cx, keystroke("backspace", None), held);
    }
    lift(cx, keystroke("backspace", None));
    assert_eq!(window::bytes(&view, cx, &receipts), b"abcd\x7f\x7f\x7f\x7f");
}
