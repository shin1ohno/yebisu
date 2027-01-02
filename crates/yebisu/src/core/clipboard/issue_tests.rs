//! Reports about what a program's copy is good for: pasting it into another
//! pane, and copying from a fullscreen program that takes the mouse.
use super::window_tests::{copied, open, pasteboard, send, text, wait};
use crate::{core::Command, live::Live};
use gpui::{Modifiers, MouseButton, TestAppContext, point, px, size};

fn focused(live: &Live) -> Option<String> {
    live.snapshot.as_ref()?.focused_pane_id.clone()
}

/// iPadOS has one pasteboard, so a write to the primary selection alone
/// (`p`) leaves it as it is.
#[gpui::test]
fn issue_1617_a_copy_in_one_pane_is_pasted_in_another(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    send(&view, cx, Command::Split);
    wait(&view, cx, "the new pane's focus", |live| {
        focused(live).is_some_and(|id| id != "t3")
    });
    peer.print("t3", "\x1b]52;c;5pel5pys\x07\x1b]52;p;b2xk\x07");
    copied(&view, cx, "日本");
    super::window_tests::until("ready for a paste", || {
        cx.run_until_parked();
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            this.terminal.input.ready
        })
    });
    let other = view
        .update(cx, |this, cx| {
            this.start_paste(false, cx);
            focused(&this.terminal.live)
        })
        .unwrap_or_else(|| panic!("no pane"));
    super::window_tests::until("the paste", || {
        crate::core::paste_test_support::pump();
        cx.run_until_parked();
        view.update(cx, |this, cx| this.poll_terminal(cx));
        !peer.probe.lock().inputs.is_empty()
    });
    let inputs = peer.probe.lock().inputs.clone();
    assert_eq!(inputs, [(other, "日本".as_bytes().to_vec())]);
}

#[gpui::test]
fn issue_1485_a_fullscreen_program_with_the_mouse_copies(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    peer.print("t3", "\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[6;1HPICK");
    wait(&view, cx, "the fullscreen program", |live| {
        text(live).contains("PICK")
    });
    peer.print("t3", "\x1b]52;c;cGktY29weQ==\x07");
    copied(&view, cx, "pi-copy");
    // The user's own selection works beside it.
    cx.run_until_parked();
    let g = view.read_with(cx, |this, _| this.terminal.geometry);
    let at =
        |column: f32| g.grid.origin + point(px(column * g.cell_width), px(5.5 * g.cell_height));
    let plain = Modifiers::none();
    cx.simulate_mouse_move(at(0.5), None, plain);
    cx.simulate_mouse_down(at(0.5), MouseButton::Left, plain);
    cx.simulate_mouse_move(at(3.5), Some(MouseButton::Left), plain);
    cx.simulate_mouse_up(at(3.5), MouseButton::Left, plain);
    let selected = view.read_with(cx, |this, _| {
        this.handoff.selection.as_ref().and_then(|s| s.text())
    });
    assert_eq!(selected.as_deref(), Some("PICK"));
    assert_eq!(pasteboard(cx).as_deref(), Some("pi-copy"));
}
