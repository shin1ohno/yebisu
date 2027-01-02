//! What is typed while the person switches to another pane, host or space.
use super::support::{Desk, popup, terminal, terminal_on, texts};
use crate::{app::Smoke, mock_peer, observation::Observation};
use gpui::{EntityInputHandler as _, TestAppContext, px, size};
use std::sync::mpsc::{self, Sender};

/// A terminal whose peer answers a switch before it shows the result, and
/// shows it only on `release`.
pub(super) fn slow_host(cx: &mut TestAppContext) -> (Desk<'_>, Sender<()>) {
    let (client, wire, release) =
        mock_peer::connect_response_first().unwrap_or_else(|e| panic!("peer: {e}"));
    let mut desk = terminal_on(cx, client, wire);
    desk.wait_for_sizes(1, 2);
    (desk, release)
}

pub(super) fn answered(desk: &mut Desk<'_>, release: &Sender<()>) {
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    desk.until("the other pane", |this| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        this.terminal.navigating.is_none()
            && this.typing_is_live()
            && snapshot.is_some_and(|s| s.focused_pane_id.as_deref() == Some("w2:p2"))
    });
}

#[gpui::test]
fn keys_typed_during_a_switch_arrive_in_the_terminal_it_shows(cx: &mut TestAppContext) {
    let (mut desk, release) = slow_host(cx);
    desk.press("a");
    desk.switch_to("w2:p2");
    desk.press("ctrl-b");
    desk.insert("p");
    // The reply alone shows nothing yet.
    desk.until("the reply", |this| {
        this.terminal
            .link
            .inbox
            .lock()
            .is_ok_and(|live| live.completed_request.is_some())
    });
    desk.press("q");
    assert!(desk.update(|this, _, _| this.typing_waits()));
    answered(&mut desk, &release);
    desk.press("ctrl-a");
    desk.press("left");
    assert_eq!(
        desk.received(),
        [
            "w1:p1:a",
            "w2:p2:ctrl-b",
            "w2:p2:p",
            "w2:p2:q",
            "w2:p2:ctrl-a",
            "w2:p2:Left"
        ]
    );
    assert_eq!(desk.notice(), None);
}

/// The window gets too small for a terminal while the switch is on its way,
/// as when the keyboard comes. What was typed for the switch waits on.
#[gpui::test]
fn a_window_too_small_does_not_end_a_switch(cx: &mut TestAppContext) {
    let (mut desk, release) = slow_host(cx);
    desk.switch_to("w2:p2");
    desk.press("p");
    desk.cx.simulate_resize(size(px(260.), px(150.)));
    desk.frames();
    assert!(desk.update(|this, _, _| this.shell.fit.too_small.is_some()));
    assert_eq!(desk.notice(), None, "it was taken for failed");
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    desk.until("the answer", |this| this.terminal.navigating.is_none());
    desk.cx.simulate_resize(size(px(1200.), px(1000.)));
    desk.frames();
    desk.fit();
    desk.until("the other pane", Smoke::typing_is_live);
    desk.press("q");
    assert_eq!(desk.received(), ["w2:p2:p", "w2:p2:q"]);
    assert_eq!(desk.notice(), None);
}

#[gpui::test]
fn a_composition_goes_where_it_was_begun(cx: &mut TestAppContext) {
    // Begun before the switch.
    let (mut desk, release) = slow_host(cx);
    desk.mark("まえ");
    desk.switch_to("w2:p2");
    desk.insert("まえ"); // UIKit ends it
    answered(&mut desk, &release);
    desk.press("a");
    assert_eq!(desk.received(), ["w1:p1:まえ", "w2:p2:a"]);
    desk.view
        .update(desk.cx, |this, _| this.terminal.link.pause());

    // Begun while the host has not answered: it goes on over the answer.
    let (mut desk, release) = slow_host(cx);
    desk.switch_to("w2:p2");
    desk.mark("あ");
    answered(&mut desk, &release);
    assert_eq!(desk.update(|this, _, _| this.composed().to_owned()), "あ");
    desk.mark("あと");
    desk.insert("後");
    assert_eq!(desk.received(), ["w2:p2:後"]);
}

#[gpui::test]
fn each_host_gets_what_was_typed_for_it(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("のこり");
    desk.update(|this, window, cx| {
        this.select_host("other-host");
        this.replace_text_in_range(None, "のこり", window, cx); // UIKit ends it
    });
    desk.press("n"); // for the host that is on its way
    assert_eq!(desk.notice(), None);
    let (client, left) = desk.next_peer_keeping_the_old();
    desk.install(client);
    desk.until("the other host", Smoke::typing_is_live);
    desk.press("ctrl-a");
    assert_eq!(desk.received(), ["w1:p1:n", "w1:p1:ctrl-a"]);
    assert_eq!(texts(&left), ["のこり"], "the host that was left");
}

#[gpui::test]
fn a_switch_asks_for_the_keyboard_once(cx: &mut TestAppContext) {
    let (mut desk, release) = slow_host(cx);
    let (records, recorded) = mpsc::sync_channel(4096);
    desk.view.update(desk.cx, |this, _| {
        this.observation = Observation::injected(records);
    });
    desk.switch_to("w2:p2");
    // The tap on the row put the keyboard away.
    desk.cx.update(|window, cx| {
        window.dismiss_virtual_keyboard();
        window.blur(cx);
    });
    assert!(desk.accepts(), "typing has a place all the time");
    answered(&mut desk, &release);
    assert!(desk.accepts());
    let requests: Vec<_> = recorded
        .try_iter()
        .filter(|record| record["kind"] == "keyboard-request")
        .map(|record| record["reason"].clone())
        .collect();
    assert_eq!(requests, ["switch-restore"]);
    desk.press("a");
    assert_eq!(desk.received(), ["w2:p2:a"]);
}

#[gpui::test]
fn a_palette_opened_during_a_switch_gives_the_keys_back(cx: &mut TestAppContext) {
    let (mut desk, release) = slow_host(cx);
    desk.switch_to("w2:p2");
    desk.update(|this, window, cx| {
        assert!(this.toggle_palette(window, cx).is_ok());
    });
    assert!(!desk.update(|this, _, _| this.terminal_has_keys()));
    desk.press("x"); // the palette's
    answered_under_a_surface(&mut desk, &release);
    desk.update(|this, window, cx| this.close_palette(window, cx));
    desk.press("a");
    assert_eq!(desk.received(), ["w2:p2:a"]);
}

fn answered_under_a_surface(desk: &mut Desk<'_>, release: &Sender<()>) {
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    desk.until("the other pane", |this: &Smoke| {
        this.terminal.navigating.is_none()
    });
}

/// Another host before the first switch is answered: what was typed for each
/// waits for its own answer, and neither is refused.
#[gpui::test]
fn two_switches_keep_what_was_typed_for_each(cx: &mut TestAppContext) {
    let (mut desk, release) = slow_host(cx);
    desk.switch_to("w2:p2");
    desk.press("a");
    desk.view
        .update(desk.cx, |this, _| this.select_host("other-host"));
    desk.press("b");
    let (client, first) = desk.next_peer_keeping_the_old();
    desk.install(client);
    desk.until("the other host", Smoke::typing_is_live);
    desk.press("c");
    assert_eq!(desk.received(), ["w1:p1:b", "w1:p1:c"]);
    assert!(desk.update(|this, _, _| this.typing_waits()), "a waits");
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    desk.until("the first answer", |this| !this.typing_waits());
    assert_eq!(texts(&first), ["a"]);
    assert_eq!(desk.notice(), None);
}

/// A popup opens over a composition, gives way to another one and closes.
/// Each composition is for the terminal it was begun in: the pane gets its
/// own, and what belongs to a popup that is gone is refused aloud.
#[gpui::test]
fn a_popup_takes_only_what_is_typed_after_it_opened(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let change = |desk: &mut Desk<'_>, open: &'static str, shown: Option<&'static str>| {
        desk.mark(open);
        desk.uikit_holds(open);
        desk.both(|live| popup(live, shown));
        let refused = desk.notice().is_some();
        desk.press("x");
        assert_eq!(desk.notice(), None, "a key ends the notice");
        refused
    };
    assert!(!change(&mut desk, "ペイン", Some("popup-1")));
    desk.mark("いち");
    desk.insert("一");
    assert!(change(&mut desk, "に", Some("popup-2")));
    assert!(change(&mut desk, "さん", None));
    desk.mark("し");
    desk.insert("四");
    assert_eq!(
        desk.received(),
        [
            "w1:p1:ペイン",
            "popup-1:x",
            "popup-1:一",
            "popup-2:x",
            "w1:p1:x",
            "w1:p1:四"
        ]
    );
}

/// A key goes down and up before the switch is answered. The program it leads
/// to asked for releases: it got the press with the promise of one, and the
/// release never came.
#[gpui::test]
fn a_key_typed_during_a_switch_is_released_for_its_program(cx: &mut TestAppContext) {
    let (mut desk, release) = slow_host(cx);
    desk.switch_to("w2:p2");
    desk.press("down");
    desk.both(|live| live.keyboard_report_all = true);
    answered(&mut desk, &release);
    desk.both(|live| live.keyboard_report_all = false);
    desk.press("up");
    assert_eq!(desk.received(), ["w2:p2:Down", "w2:p2:Down^", "w2:p2:Up"]);
}
