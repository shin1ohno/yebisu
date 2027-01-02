//! Control-Command-F is a Mac's full-screen chord, and yebisu runs there as
//! an iPad app: with Command as Ctrl on it must not become Control-F (#1795).
use super::*;
use window::{bytes, events, herdr1, herdr2, keystroke, lift, press};

fn chord(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) {
    for command_control in [false, true] {
        for priority in [false, true] {
            view.update(cx, |this, _| {
                this.terminal.input.options.command_control = command_control;
                this.actions.terminal_priority = priority;
            });
            let chord = keystroke("ctrl-cmd-f", None);
            assert!(
                !press(view, cx, chord.clone(), false),
                "taken with Command as Ctrl {command_control}, priority {priority}"
            );
            lift(cx, chord);
        }
    }
}

#[gpui::test]
fn issue_1795_the_full_screen_chord_reaches_the_system(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, true);
    chord(&view, cx);
    assert_eq!(events(&view, cx, &receipts), []);
    view.update(cx, |this, _| this.terminal.link.pause());

    let (view, cx, receipts) = herdr2(cx, false);
    chord(&view, cx);
    assert_eq!(bytes(&view, cx, &receipts), b"");
    // Command-F alone is still the program's Control-F.
    let plain = keystroke("cmd-f", None);
    assert!(press(&view, cx, plain.clone(), false));
    lift(cx, plain);
    assert_eq!(bytes(&view, cx, &receipts), [0x06]);
}
