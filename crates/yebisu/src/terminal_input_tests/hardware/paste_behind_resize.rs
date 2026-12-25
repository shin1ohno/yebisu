//! A paste while the terminal waits for a frame of its new size, as just
//! after the software keyboard came up, waits in line with what is typed.
use super::*;
use crate::app::Smoke;
use gpui::{ClipboardItem, Context, Entity, VisualTestContext, Window};
use window::{bytes, events, herdr1, herdr2, text};

const COMMANDS: &str = "echo a\necho b\n";

/// Runs `act` while the requested size is one column more than the frame,
/// then lets the matching frame arrive.
fn while_resizing(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>),
) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let surface = this.terminal.live.surface.clone();
            let columns = surface.map_or(0, |surface| surface.frame.width);
            let Some(size) = &mut this.terminal.size else {
                panic!("the drawn terminal requested no size");
            };
            size.surface_size.cols = columns + 1;
            this.refresh_terminal_input();
            this.sync_handoff();
            assert!(!this.terminal.input.ready, "nothing is pending");
            assert!(this.terminal.input.destination.is_some());
            act(this, window, cx);
            let status = &this.terminal.live.status;
            assert!(!status.contains("refused"), "{status}");
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.flush_terminal();
        })
    });
    cx.run_until_parked();
}

fn paste_between_letters(this: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>) {
    let paste = this.native_edit_availability(window).map(|can| can.paste);
    assert_eq!(paste, Some(true), "the menu's Paste is off");
    this.replace_text_in_range(None, "w", window, cx);
    this.start_paste(false, cx);
    this.replace_text_in_range(None, "x", window, cx);
}

#[gpui::test]
fn review_14725627305_a_paste_during_a_resize_arrives_in_order(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string(COMMANDS.into()));
    while_resizing(&view, cx, paste_between_letters);
    assert_eq!(
        events(&view, cx, &receipts),
        [
            text("w"),
            ClientPaneInputEvent::Paste(COMMANDS.into()),
            text("x")
        ]
    );
}

#[gpui::test]
fn review_14725627305_a_paste_during_a_herdr_2_resize_arrives_in_order(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr2(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string(COMMANDS.into()));
    while_resizing(&view, cx, paste_between_letters);
    assert_eq!(
        String::from_utf8_lossy(&bytes(&view, cx, &receipts)).replace('\r', "\n"),
        format!("w{COMMANDS}x")
    );
}

/// A long paste is encoded off the UI thread, so it does not wait in the
/// line of typed keys: with nothing typed before it, it still arrives.
#[gpui::test]
fn review_14725627305_a_long_paste_during_a_resize_arrives(cx: &mut TestAppContext) {
    let long = "0123456789abcdef".repeat(8 * 1024);
    let (view, cx, receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string(long.clone()));
    while_resizing(&view, cx, |this, window, cx| {
        this.start_paste(false, cx);
        this.replace_text_in_range(None, "x", window, cx);
    });
    let received = events(&view, cx, &receipts);
    assert!(
        received == [ClientPaneInputEvent::Paste(long), text("x")],
        "{} events",
        received.len()
    );
}

/// So much waits already that the paste has no place in the line.
fn paste_behind_a_full_line(this: &mut Smoke, _: &mut Window, cx: &mut Context<Smoke>) {
    let Some(destination) = this.terminal.input.destination.clone() else {
        panic!("no destination");
    };
    let key = |text: &str| GeneratedInput {
        destination: destination.clone(),
        event: ClientPaneInputEvent::TextCommit(text.into()),
    };
    let word = "x".repeat(1024);
    assert!((0..100_000).any(|_| !this.send_terminal(key(&word))));
    this.start_paste(false, cx);
    assert_eq!(
        this.paste_notice_text(),
        Some(crate::paste_notice::NO_INPUT)
    );
    this.terminal.live.status.clear();
}

#[gpui::test]
fn issue_810_a_paste_that_finds_no_place_in_the_line_says_so(cx: &mut TestAppContext) {
    let (view, cx, _receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string(COMMANDS.into()));
    while_resizing(&view, cx, paste_behind_a_full_line);
}

#[gpui::test]
fn issue_810_a_herdr_2_paste_that_finds_no_place_in_the_line_says_so(cx: &mut TestAppContext) {
    let (view, cx, _receipts) = herdr2(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string(COMMANDS.into()));
    while_resizing(&view, cx, paste_behind_a_full_line);
}
