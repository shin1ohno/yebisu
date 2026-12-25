//! #1025: a mouse's middle button does nothing in the terminal.
use super::*;
use gpui::{ClipboardItem, Modifiers, MouseButton, VisualTestContext};
use window::{events, herdr1};

const COPIED: &str = "line one\nline two";

fn click(cx: &mut VisualTestContext, button: MouseButton) {
    let at = cx
        .debug_bounds("terminal-input")
        .unwrap_or_else(|| panic!("the terminal is not drawn"))
        .center();
    cx.simulate_mouse_down(at, button, Modifiers::none());
    cx.simulate_mouse_up(at, button, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1025_a_middle_click_pastes_nothing(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string(COPIED.into()));
    click(cx, MouseButton::Middle);
    assert_eq!(events(&view, cx, &receipts), []);
    view.read_with(cx, |this, _| {
        assert_eq!(this.handoff.clipboard_reads, 0, "the clipboard was read");
        assert!(this.handoff.selection.is_none(), "a selection began");
    });
    assert!(cx.debug_bounds("edit-bar").is_none(), "a menu opened");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(COPIED));
    // The same point takes the buttons the terminal does listen to.
    click(cx, MouseButton::Left);
    assert!(
        view.read_with(cx, |this, _| this.handoff.selection.is_some()),
        "the click missed the terminal"
    );
}
