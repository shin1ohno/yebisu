//! A paste has its place among the keys, on the way to the wire as well.
use super::support::{Desk, terminal};
use crate::{handoff::AsyncPublicationGate, input_target::Until};
use gpui::{ClipboardItem, TestAppContext};
use std::{sync::Arc, time::Instant};

fn copy(desk: &mut Desk<'_>, text: &str) {
    desk.cx
        .write_to_clipboard(ClipboardItem::new_string(text.into()));
}

/// While the connection writes a large paste its queue fills up, and what is
/// typed on waits outside of it. A second paste did not wait there: it found
/// the queue full and was dropped, or overtook the letters.
#[gpui::test]
fn a_paste_waits_with_the_keys_for_a_busy_connection(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let (gate, control) = AsyncPublicationGate::new();
    desk.update(|this, _, _| this.input_port.pastes.publication_gate = Some(gate));
    copy(&mut desk, "FIRST");
    desk.press("cmd-v");
    for _ in 0..100 {
        desk.press("x");
    }
    copy(&mut desk, "SECOND");
    desk.press("cmd-v");
    desk.press("enter");
    control.release();
    desk.until("the end of both", |this| {
        this.input_port.pastes.running == 0 && !this.terminal.link.holds_paste(2)
    });
    let received = desk.received();
    let keys = received.iter().filter(|event| *event == "w1:p1:x").count();
    assert_eq!(keys, 100);
    assert_eq!(received[0], "w1:p1:[FIRST]");
    assert_eq!(received[101..], ["w1:p1:[SECOND]", "w1:p1:Enter"]);
    assert_eq!(desk.notice(), None);
}

/// Two switches are over at once. The refusal of what was typed for the one
/// threw away the paste for the other, which was behind it in the same batch.
#[gpui::test]
fn a_refusal_leaves_the_paste_behind_it_alone(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let ask = |desk: &mut Desk<'_>, serial| {
        desk.update(|this, _, cx| {
            let until = Until::Command(serial);
            this.terminal.switch.ask(until, Instant::now());
            this.sync_input(None, cx);
        });
    };
    ask(&mut desk, 1);
    desk.press("l");
    ask(&mut desk, 2);
    copy(&mut desk, "KEPT");
    desk.press("cmd-v");
    desk.both(|live| {
        live.core.answered = 2;
        live.core.led = Arc::new(vec![(2, "w1:p1".into())]);
    });
    desk.update(|this, _, cx| {
        this.poll_input_transport(Instant::now(), cx);
        this.sync_input(None, cx);
    });
    assert!(desk.notice().is_some(), "the letter had no terminal");
    desk.until("the paste", |this| this.input_port.pastes.running == 0);
    assert_eq!(desk.received(), ["w1:p1:[KEPT]"]);
}

/// Paste in the key row or a menu with no terminal to take it: the same
/// notice as for a key.
#[gpui::test]
fn a_paste_without_a_terminal_is_refused_aloud(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    copy(&mut desk, "NOWHERE");
    desk.update(|this, _, _| this.terminal.reconnect.suspended = true);
    desk.frames();
    desk.update(|this, _, cx| this.start_paste(false, cx));
    assert!(desk.notice().is_some(), "refused in silence");
}
