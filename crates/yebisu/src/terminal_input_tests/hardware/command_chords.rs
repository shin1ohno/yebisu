//! Command chords that are not the program's: a Copy with nothing selected
//! (#866) and the system's Control-Command chords (#1356).
use super::*;
use window::{bytes, commit, events, herdr1, herdr2, keystroke, lift, press, text};

fn keep(cx: &mut gpui::VisualTestContext) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("keep".into()));
}

fn copy_five_times(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) {
    for _ in 0..5 {
        press(view, cx, keystroke("cmd-c", Some("c")), false);
        lift(cx, keystroke("cmd-c", Some("c")));
    }
    let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard.as_deref(), Some("keep"));
    view.read_with(cx, |this, _| assert_eq!(this.handoff.clipboard_writes, 0));
}

#[gpui::test]
fn issue_866_copy_with_nothing_selected_types_no_c(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, true);
    keep(cx);
    copy_five_times(&view, cx);
    assert_eq!(events(&view, cx, &receipts), []);
    view.update(cx, |this, _| this.terminal.link.pause());

    let (view, cx, receipts) = herdr2(cx, true);
    keep(cx);
    copy_five_times(&view, cx);
    assert_eq!(bytes(&view, cx, &receipts), b"");
}

#[gpui::test]
fn issue_1356_the_emoji_chord_passes_and_the_emoji_is_typed(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    for terminal_priority in [false, true] {
        view.update(cx, |this, _| {
            this.terminal.input.options.command_control = true;
            this.actions.terminal_priority = terminal_priority;
        });
        // No text here: what UIKit does with the chord is the device's.
        let chord = keystroke("ctrl-cmd-space", None);
        assert!(
            !press(&view, cx, chord.clone(), false),
            "the chord stopped before UIKit"
        );
        lift(cx, chord);
        commit(&view, cx, "😀");
    }
    assert_eq!(events(&view, cx, &receipts), [text("😀"), text("😀")]);
}
