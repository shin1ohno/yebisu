use crate::input_port::tests::support::{Desk, terminal, texts};
use gpui::{ClipboardItem, EntityInputHandler, TestAppContext, point, px, size};
use std::sync::Arc;

fn open(desk: &mut Desk<'_>) {
    desk.update(|this, window, cx| this.begin_settings_modal(window, cx));
}
fn close(desk: &mut Desk<'_>) {
    desk.update(|this, window, cx| this.end_settings_modal(window, cx));
}

/// Every callback UIKit can make while the sheet covers the terminal finds
/// no text, and what it brings goes nowhere.
fn refuses_everything(desk: &mut Desk<'_>) {
    desk.update(|this, window, cx| {
        assert!(!this.accepts_text_input(window, cx));
        let mut actual = Some(0..1);
        assert!(this.text_for_range(0..1, &mut actual, window, cx).is_none());
        assert!(actual.is_none());
        assert!(this.selected_text_range(false, window, cx).is_none());
        assert!(this.marked_text_range(window, cx).is_none());
        assert!(this.text_length_utf16(window, cx).is_none());
        let at = point(px(0.), px(0.));
        let bounds = gpui::Bounds::new(at, size(px(100.), px(100.)));
        assert!(this.bounds_for_range(0..1, bounds, window, cx).is_none());
        assert!(this.character_index_for_point(at, window, cx).is_none());
        this.set_selected_text_range(0..99, window, cx);
        this.unmark_text(window, cx);
        this.replace_text_in_range(None, "must not send", window, cx);
        this.replace_and_mark_text_in_range(None, "候補", Some(0..1), window, cx);
        assert_eq!(this.composed(), "");
        let reads = this.input_port.pastes.clipboard_reads;
        this.start_paste(false, cx);
        this.copy_selection(cx);
        assert_eq!(this.input_port.pastes.clipboard_reads, reads);
        assert_eq!(this.handoff.clipboard_writes, 0);
        assert!(
            this.run_action(sheprd_commands::Command::ToggleSidebar)
                .is_err()
        );
    });
}

#[gpui::test]
fn the_sheet_takes_no_text_and_leaves_the_terminal_what_is_its(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.insert("before");
    desk.mark("old");
    open(&mut desk);
    refuses_everything(&mut desk);
    desk.down("enter"); // held while the sheet closes
    close(&mut desk);
    desk.held("enter");
    desk.up("enter");
    desk.insert("after");
    assert_eq!(
        desk.received(),
        ["w1:p1:before", "w1:p1:old", "w1:p1:after"],
        "the composition is the terminal's; the sheet's keys are nobody's"
    );
    // A terminal that ended under the sheet leaves no place for text.
    open(&mut desk);
    desk.update(|this, _, _| this.terminal.open = false);
    close(&mut desk);
    assert!(!desk.update(|this, _, _| this.terminal_has_keys()));
}

/// A paste belongs to the terminal it was asked for: it arrives there once,
/// whatever is open by then, or the person is told that it did not (F19,
/// F22).
#[gpui::test]
fn a_paste_under_the_sheet_reaches_its_own_terminal_only(cx: &mut TestAppContext) {
    for change in ["none", "host", "connection", "boot", "pane"] {
        let mut desk = terminal(cx);
        desk.cx
            .write_to_clipboard(ClipboardItem::new_string("LATE_PASTE".into()));
        let (gate, control) = crate::handoff::AsyncPublicationGate::new();
        desk.update(|this, window, cx| {
            this.input_port.pastes.publication_gate = Some(gate);
            this.start_paste(false, cx);
            assert_eq!(this.input_port.pastes.running, 1);
            this.begin_settings_modal(window, cx);
        });
        let mut left = None;
        match change {
            "host" => {
                desk.update(|this, _, _| this.select_host("other-host"));
                let (client, old) = desk.next_peer_keeping_the_old();
                desk.install(client);
                left = Some(old);
            }
            "connection" => {
                let (client, old) = desk.next_peer_keeping_the_old();
                desk.install(client);
                left = Some(old);
            }
            "boot" => desk.both(|live| {
                if let Some(snapshot) = live.snapshot.as_mut() {
                    Arc::make_mut(snapshot).boot_id = "new-boot".into();
                }
                if let Some(surface) = live.surface.as_mut() {
                    Arc::make_mut(surface).boot_id = "new-boot".into();
                }
            }),
            "pane" => desk.both(|live| {
                if let Some(snapshot) = live.snapshot.as_mut() {
                    Arc::make_mut(snapshot).focused_pane_id = Some("w1:p3".into());
                }
            }),
            _ => {}
        }
        refuses_everything(&mut desk);
        desk.update(|this, _, _| this.actions.key_status = None);
        control.release();
        desk.until("the end of the paste", |this| {
            this.input_port.pastes.running == 0
        });
        close(&mut desk);
        // Not by `live.status`: the next frame writes its own there.
        let refused = desk.update(|this, _, _| this.actions.key_status.take());
        let refused = refused.map(|status| status.text);
        let gone = matches!(change, "connection" | "boot");
        assert_eq!(refused.is_some(), gone, "{change}: {refused:?}");
        if change != "boot" {
            desk.insert("fresh");
            let expected: &[_] = match change {
                "none" => &["w1:p1:[LATE_PASTE]", "w1:p1:fresh"],
                "pane" => &["w1:p1:[LATE_PASTE]", "w1:p3:fresh"],
                _ => &["w1:p1:fresh"],
            };
            assert_eq!(desk.received(), expected, "{change}");
        }
        if let Some(old) = left {
            let expected: &[_] = if change == "host" {
                &["[LATE_PASTE]"]
            } else {
                &[]
            };
            assert_eq!(texts(&old), expected);
        }
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}
