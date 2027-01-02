//! A tap on a pane while something holds input or the mailbox.
use super::*;
use crate::shell::swipe::touch::while_busy;

/// "Tap terminal to type" is over after a tap on a pane's name or border too:
/// the focus moves there, so what is typed next must arrive.
#[gpui::test]
fn a_tap_on_a_panes_name_ends_a_hold_as_a_tap_on_its_text_does(cx: &mut TestAppContext) {
    let (view, cx, wire) = three_panes(cx, "pane-tap-held");
    arrives(&view, cx, 2, "the new pane has the focus");
    tap_pane(&view, cx, 2);
    typed(&view, cx, &wire, "before");
    let middle = places(&view, cx, 1).0;
    let name = places(&view, cx, 0).1 + point(px(40.), px(-6.));
    for (at, pane) in [(middle, 1), (name, 0)] {
        view.update(cx, |this, _| {
            this.terminal.input.hold_until_tap("This space was closed.");
        });
        tap(cx, at);
        arrives(&view, cx, pane, "the tapped pane");
        typed(&view, cx, &wire, &format!("into-{pane}"));
    }
}

/// The reader thread holds the mailbox while it applies a publication; a tap
/// at that moment is kept, not answered with "try again".
#[gpui::test]
fn a_tap_on_a_pane_that_meets_a_busy_mailbox_still_focuses_it(cx: &mut TestAppContext) {
    let (view, cx, receipts, other) = herdr1(cx);
    let (there, _) = places(&view, cx, 1);
    focuses(&receipts);
    // Copy on selection must not take the one cell of a tap that is kept.
    let copies = view.update(cx, |this, _| {
        this.handoff.copy_on_select = true;
        this.handoff.clipboard_writes
    });
    while_busy(
        &view,
        cx,
        there,
        &[TouchPhase::Started, TouchPhase::Ended],
        |_| {},
    );
    assert_eq!(focuses(&receipts), [other]);
    assert_eq!(
        view.read_with(cx, |this, _| this.handoff.clipboard_writes),
        copies
    );
}
