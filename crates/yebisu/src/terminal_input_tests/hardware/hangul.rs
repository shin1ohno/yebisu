//! App Store review 14771703970: Hangul arrives as whole syllables. UIKit
//! can deliver it as marked text, or by deleting and retyping a syllable.
use super::*;
use gpui::{Modifiers, ModifiersChangedEvent};
use window::{bytes, commit, events, herdr1, herdr2, keystroke, lift, mark, press};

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
    assert_eq!(committed(events(&view, cx, &receipts)), "한글");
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

/// App Store review 14964873724: with a Magic Keyboard 있어 arrived as 이ㅆ어.
/// ㅆ takes Shift, so Shift goes down and up inside the syllable, and none of
/// it may end what the input method composes.
#[gpui::test]
fn review_14964873724_a_shifted_final_stays_in_its_syllable(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    let shift = |cx: &mut gpui::VisualTestContext, shift: bool| {
        cx.simulate_event(ModifiersChangedEvent {
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            capslock: Default::default(),
        });
    };
    mark(&view, cx, "ㅇ");
    mark(&view, cx, "이");
    shift(cx, true);
    let tt = keystroke("shift-t", None);
    assert!(
        !press(&view, cx, tt.clone(), false),
        "the key is the input method's"
    );
    mark(&view, cx, "있");
    lift(cx, tt);
    shift(cx, false);
    // The next syllable: the first is finished with it.
    assert!(!press(&view, cx, keystroke("d", None), false));
    commit(&view, cx, "있");
    mark(&view, cx, "ㅇ");
    mark(&view, cx, "어");
    commit(&view, cx, "어");
    assert_eq!(committed(events(&view, cx, &receipts)), "있어");

    // By deleting and retyping, the other way UIKit has.
    commit(&view, cx, "이");
    shift(cx, true);
    press(&view, cx, keystroke("backspace", None), false);
    lift(cx, keystroke("backspace", None));
    commit(&view, cx, "있");
    shift(cx, false);
    commit(&view, cx, "어");
    assert_eq!(line(&events(&view, cx, &receipts)), "있어");
}

/// An App Store review of a rival: with a hardware keyboard the Chinese colon
/// and brackets came out as ASCII. They take Shift and no composition, so the
/// key must go on to the input method, whose mark is what arrives.
#[gpui::test]
fn review_7454459923_full_width_marks_are_the_input_methods(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    for (key, typed) in [("shift-;", "："), ("shift-9", "（"), ("shift-0", "）")] {
        assert!(!press(&view, cx, keystroke(key, None), false), "{key}");
        commit(&view, cx, typed);
        lift(cx, keystroke(key, None));
    }
    assert_eq!(committed(events(&view, cx, &receipts)), "：（）");
}
