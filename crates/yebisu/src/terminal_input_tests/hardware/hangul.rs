//! App Store review 14771703970: Hangul arrives as whole syllables. UIKit
//! can deliver it as marked text, or by deleting and retyping a syllable.
use super::*;
use window::{bytes, commit, events, herdr1, herdr2, keystroke, lift, mark, press, text};

/// The line a program shows after these events.
fn line(events: &[ClientPaneInputEvent]) -> String {
    let mut line = String::new();
    for event in events {
        match event {
            ClientPaneInputEvent::TextCommit(text) => line.push_str(text),
            ClientPaneInputEvent::Key {
                code: ClientKeyCode::Backspace,
                kind: ClientKeyKind::Press,
                ..
            } => {
                line.pop();
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    line
}

fn compose(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) {
    for syllable in [["ㅎ", "하", "한"], ["ㄱ", "그", "글"]] {
        for jamo in syllable {
            mark(view, cx, jamo);
        }
        commit(view, cx, syllable[2]);
    }
}

fn retype(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) {
    for syllable in [["ㅎ", "하", "한"], ["ㄱ", "그", "글"]] {
        for (index, jamo) in syllable.into_iter().enumerate() {
            if index > 0 {
                press(view, cx, keystroke("backspace", None), false);
                lift(cx, keystroke("backspace", None));
            }
            commit(view, cx, jamo);
        }
    }
}

#[gpui::test]
fn review_14771703970_composed_hangul_is_sent_as_whole_syllables(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    compose(&view, cx);
    assert_eq!(events(&view, cx, &receipts), [text("한"), text("글")]);
}

#[gpui::test]
fn review_14771703970_retyped_hangul_leaves_whole_syllables(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    retype(&view, cx);
    assert_eq!(line(&events(&view, cx, &receipts)), "한글");
}

#[gpui::test]
fn review_14771703970_hangul_reaches_a_herdr2_program(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr2(cx, false);
    compose(&view, cx);
    retype(&view, cx);
    assert_eq!(
        String::from_utf8_lossy(&bytes(&view, cx, &receipts)),
        "한글ㅎ\u{7f}하\u{7f}한ㄱ\u{7f}그\u{7f}글"
    );
}
