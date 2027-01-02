//! #2099, #1285: Control-V in a pane that runs an agent pastes the iPad's
//! clipboard; the agent would look at the host's. A shell or an editor
//! still gets ^V. The Herdr 2 half is in `core/paste_choice_tests.rs`.
use super::*;
use crate::{
    app::Smoke,
    shell::key_band::{Action, bar::Placement},
};
use gpui::{ClipboardItem, Entity, VisualTestContext};
use window::{commit, events, herdr1, keystroke, lift, press};

fn paste(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Paste(text.into())
}

fn control_v() -> ClientPaneInputEvent {
    expected_key(
        ClientKeyCode::Char('v'),
        CONTROL,
        ClientKeyKind::Press,
        false,
    )
}

fn press_control_v(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let key = keystroke("ctrl-v", None);
    press(view, cx, key.clone(), false);
    press(view, cx, key.clone(), true);
    lift(cx, key);
    cx.run_until_parked();
}

/// The fixture's focused pane runs Claude; `close_agent` leaves a shell.
fn close_agent(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.snapshot.as_deref() else {
            panic!("snapshot");
        };
        assert!(!shown.agents.is_empty(), "the fixture has no agent");
        let mut snapshot = shown.clone();
        snapshot.agents.clear();
        let snapshot = Arc::new(snapshot);
        this.terminal.live.snapshot = Some(snapshot.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.snapshot = Some(snapshot),
            Err(_) => panic!("inbox"),
        }
    });
}

#[gpui::test]
fn issue_2099_control_v_pastes_the_ipads_text_into_an_agent(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string("paste-probe".into()));
    press_control_v(&view, cx);
    assert_eq!(events(&view, cx, &receipts), [paste("paste-probe")]);
}

#[gpui::test]
fn issue_2099_control_v_from_the_key_row_pastes_into_an_agent(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string("paste-probe".into()));
    // The row of terminal keys shows over a floating software keyboard.
    view.update(cx, |this, cx| {
        let mut insets = gpui::WindowInsets::default();
        insets.ime.bottom = px(48.);
        this.shell.fit.insets = Some(insets);
        this.shell.fit.hardware_keyboard_attached = false;
        this.shell.fit.keyboard_placement = Placement::Floating;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.press_key_band(Action::Control, window, cx)
        })
    });
    commit(&view, cx, "v");
    commit(&view, cx, "v");
    assert_eq!(
        events(&view, cx, &receipts),
        [paste("paste-probe"), window::text("v")]
    );
}

#[gpui::test]
fn issue_2099_control_v_stays_a_key_without_an_agent_or_a_clipboard(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem { entries: vec![] });
    let key = keystroke("ctrl-v", None);
    press(&view, cx, key.clone(), false);
    lift(cx, key.clone());
    assert_eq!(events(&view, cx, &receipts), [control_v()], "no clipboard");
    let (view, cx, receipts) = herdr1(cx, false);
    close_agent(&view, cx);
    cx.write_to_clipboard(ClipboardItem::new_string("paste-probe".into()));
    press(&view, cx, key.clone(), false);
    lift(cx, key);
    assert_eq!(events(&view, cx, &receipts), [control_v()], "a shell");
}

#[gpui::test]
fn issue_1285_paste_image_with_only_text_pastes_the_text(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string("plain text".into()));
    let key = keystroke("cmd-shift-v", None);
    press(&view, cx, key.clone(), false);
    lift(cx, key);
    assert_eq!(events(&view, cx, &receipts), [paste("plain text")]);
}
