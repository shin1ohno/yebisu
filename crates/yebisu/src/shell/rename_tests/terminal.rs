//! The terminal around a rename (issue AC5): what it was composing goes to
//! it once, nothing reaches it while the field is up, and what is typed
//! after the field closed is the terminal's again, without a tap.
use super::*;
use crate::input_port::tests::support::{self, Desk};
use gpui::{ClipboardItem, EntityInputHandler};

fn over_a_space(desk: &mut Desk<'_>) {
    opened(
        &desk.view.clone(),
        desk.cx,
        space("w1"),
        RenameAnchor::SpaceRow,
    );
}

#[gpui::test]
fn a_composition_stays_with_the_terminal(cx: &mut gpui::TestAppContext) {
    let mut desk = support::terminal(cx);
    desk.mark("にほ");
    desk.update(|this, window, cx| {
        let target = this
            .rename_target(space("w1"))
            .unwrap_or_else(|| panic!("fixture: no rename target"));
        this.begin_rename(target, RenameAnchor::SpaceRow);
        // UIKit ends the composition it still has.
        this.replace_text_in_range(None, "にほ", window, cx);
        assert!(this.field_has_cursor(RENAME));
    });
    assert_eq!(desk.received(), ["w1:p1:にほ"], "once, and to its pane");
    let view = desk.view.clone();
    assert_eq!(typed(&view, desk.cx).as_deref(), Some("repo"));
}

#[gpui::test]
fn nothing_reaches_peer_while_open(cx: &mut gpui::TestAppContext) {
    let mut desk = support::terminal(cx);
    over_a_space(&mut desk);
    desk.cx
        .write_to_clipboard(ClipboardItem::new_string("paste".into()));
    desk.press("q");
    desk.insert("x");
    desk.press("cmd-v");
    desk.press("cmd-b");
    desk.press("ctrl-c");
    desk.mark("ぷ");
    desk.insert("プ");
    assert_eq!(desk.received(), [""; 0], "input reached the peer");
    let view = desk.view.clone();
    assert_eq!(typed(&view, desk.cx).as_deref(), Some("qxpasteプ"));
}

/// Escape gives the cursor back to the terminal: the next key is its own.
#[gpui::test]
fn first_key_after_close_once(cx: &mut gpui::TestAppContext) {
    let mut desk = support::terminal(cx);
    over_a_space(&mut desk);
    desk.mark("ship");
    // The input source's own Escape ends the composition first.
    desk.unmark();
    desk.press("escape");
    let view = desk.view.clone();
    assert_eq!(phase(&view, desk.cx), None);
    desk.press("z");
    desk.mark("か");
    desk.insert("か");
    assert_eq!(desk.received(), ["w1:p1:z", "w1:p1:か"]);
}

/// Return sends the name; the same press does nothing in the terminal, also
/// when it repeats, and what is typed next is the terminal's.
#[gpui::test]
fn return_sends_the_name_and_ends_there(cx: &mut gpui::TestAppContext) {
    let mut desk = support::terminal(cx);
    over_a_space(&mut desk);
    desk.insert("ship");
    desk.down("enter");
    desk.held("enter");
    desk.up("enter");
    let view = desk.view.clone();
    assert_eq!(phase(&view, desk.cx), None);
    assert_eq!(
        renames(&view, &desk.wire, desk.cx),
        [r#"workspace.rename {"workspace_id":"w1","label":"ship"}"#]
    );
    desk.until("answer to the rename", |this| {
        this.shell.rename.pending.is_none()
    });
    desk.press("z");
    assert_eq!(desk.received(), ["w1:p1:z"]);
}

/// The key band (none while the field has the keyboard) and its presses.
#[gpui::test]
fn key_band_gone_while_open(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    view.read_with(cx, |this, _| {
        assert!(this.native_field_open());
        let ime = gpui::Edges::default();
        assert_eq!(
            this.key_band_now(crate::layout::Size::new(800., 1000.), &ime),
            0.0
        );
    });
}
