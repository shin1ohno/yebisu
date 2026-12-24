//! SH1-156 real event adapters; receipts end at a FIFO sentinel, not a sleep.
//! These fixtures prove app routing, not physical UIKit callback delivery.
use crate::{
    app::Smoke,
    live::Live,
    mock_peer,
    navigation_order_tests::peer::{P1, P2, Say, bench},
};
use gpui::{
    Context, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    Window,
};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// The first frame has arrived: snapshot and surface give an input
/// destination. `live.connected` alone can precede them, and a test that then
/// asserts input readiness raced the frame (check job 134168722774).
pub(crate) fn has_destination(this: &Smoke) -> bool {
    crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation).is_some()
}
pub(crate) fn wait_frame(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    ready: impl Fn(&Smoke) -> bool,
) {
    wait_update(view, cx, "SH1-156 frame timeout", |this| ready(this));
}

pub(crate) fn wait_update(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    timeout_message: &str,
    mut ready: impl FnMut(&mut Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            ready(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "{timeout_message}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn key(
    this: &mut Smoke,
    name: &'static str,
    held: bool,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) {
    this.terminal_key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap_or_else(|e| panic!("key: {e}")),
            is_held: held,
            prefer_character_input: false,
        },
        window,
        cx,
    );
}
pub(crate) fn release(
    this: &mut Smoke,
    name: &'static str,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) {
    this.terminal_key_up(
        &KeyUpEvent {
            keystroke: Keystroke::parse(name).unwrap_or_else(|e| panic!("key: {e}")),
        },
        window,
        cx,
    );
}
pub(crate) fn install(this: &mut Smoke, client: sheprd_client::Client) {
    this.select_host("sandbox");
    let generation = this.terminal.link.reset();
    this.terminal.link.install(generation, Ok(client));
    this.terminal.open = true;
}
pub(crate) fn prepare(this: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>) {
    this.terminal_focus.focus(window, cx);
    this.terminal.size = None;
    this.refresh_terminal_input();
    this.sync_handoff();
}
pub(crate) fn select(this: &mut Smoke, range: bool, window: &mut Window, cx: &mut Context<Smoke>) {
    this.toggle_selection();
    if range {
        this.terminal.geometry = crate::input_geometry::InputGeometry {
            grid: gpui::Bounds::new(
                gpui::point(gpui::px(0.), gpui::px(0.)),
                gpui::size(gpui::px(640.), gpui::px(480.)),
            ),
            cell_width: 8.,
            cell_height: 20.,
            slide: None,
        };
        this.selection_down(
            &gpui::MouseDownEvent {
                position: gpui::point(gpui::px(12.), gpui::px(30.)),
                button: gpui::MouseButton::Left,
                click_count: 1,
                modifiers: Default::default(),
                first_mouse: false,
            },
            window,
            cx,
        );
        assert!(
            this.handoff.selection.is_some(),
            "real selection adapter must select a cell"
        );
    }
}
/// A reader holding the inbox may leave readiness unchanged. In that case
/// the caller must wait for another update before sending a wire fence.
pub(crate) fn try_sentinel(this: &mut Smoke, pane: &str) -> bool {
    this.terminal.size = None;
    this.refresh_terminal_input();
    this.flush_terminal();
    if !this.terminal.input.flushed() {
        return false;
    }
    this.terminal
        .link
        .handle
        .as_ref()
        .unwrap_or_else(|| panic!("handle"))
        .send_input(
            "boot-v1",
            pane,
            [ClientPaneInputEvent::Paste("SH1-156-end".into())],
        )
        .unwrap_or_else(|e| panic!("sentinel: {e}"));
    true
}

pub(crate) fn sentinel(this: &mut Smoke, pane: &str) {
    assert!(
        try_sentinel(this, pane),
        "drain size-held inputs before sentinel"
    );
}
pub(crate) fn receive(
    wire: &mpsc::Receiver<ClientMessage>,
    pane: &str,
) -> Vec<ClientPaneInputEvent> {
    let mut result = Vec::new();
    loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"));
        match message {
            ClientMessage::ClientShellPaneInput { pane_id, events } => {
                assert_eq!(pane_id, pane, "no input to a stale target");
                for event in events {
                    if event == ClientPaneInputEvent::Paste("SH1-156-end".into()) {
                        return result;
                    }
                    result.push(event);
                }
            }
            ClientMessage::ClientShellPopupInput { .. } => panic!("input escaped to popup"),
            _ => {}
        }
    }
}
pub(crate) fn expected_key(
    code: ClientKeyCode,
    modifiers: u8,
    kind: ClientKeyKind,
    report: bool,
) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code,
        modifiers,
        kind,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: report,
        physical_key_id: None,
        windows_record: None,
    }
}

#[gpui::test]
fn sh1_156_selection_new_press_resumes_without_discarded_commit(cx: &mut TestAppContext) {
    for report in [false, true] {
        for range in [false, true] {
            let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
            let (client, wire) =
                mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
            view.update(cx, |this, _| install(this, client));
            wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
            cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    prepare(this, window, cx);
                    this.terminal
                        .link
                        .inbox
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .keyboard_report_all = report;
                    this.terminal.input.fresh_gesture();
                    this.replace_and_mark_text_in_range(None, "discarded", None, window, cx);
                    select(this, range, window, cx);
                    this.replace_text_in_range(None, "discarded", window, cx);
                    // A repeat from an earlier press must neither exit selection nor leak.
                    key(this, "ctrl-a", true, window, cx);
                    assert!(this.handoff.select_mode, "repeat exited selection");
                    if range {
                        key(this, "cmd-c", false, window, cx);
                        release(this, "cmd-c", window, cx);
                        assert!(this.handoff.select_mode, "Copy exited selection");
                        assert_eq!(this.handoff.clipboard_writes, 1);
                    }
                    key(this, "ctrl-a", false, window, cx);
                    assert!(!this.handoff.select_mode, "fresh key retained Select mode");
                    assert!(this.handoff.selection.is_none(), "default clears highlight");
                    this.replace_text_in_range(None, "discarded", window, cx);
                    release(this, "ctrl-a", window, cx);
                    key(this, "left", false, window, cx);
                    release(this, "left", window, cx);
                    assert!(
                        this.terminal.input.requires_gesture(),
                        "key retired no native IME session"
                    );
                    sentinel(this, "w1:p1");
                })
            });
            let mut expected = Vec::new();
            for (code, modifiers) in [(ClientKeyCode::Char('a'), 2), (ClientKeyCode::Left, 0)] {
                expected.push(expected_key(
                    code.clone(),
                    modifiers,
                    ClientKeyKind::Press,
                    report,
                ));
                if report {
                    expected.push(expected_key(
                        code,
                        modifiers,
                        ClientKeyKind::Release,
                        report,
                    ));
                }
            }
            assert_eq!(
                receive(&wire, "w1:p1"),
                expected,
                "selection range={range}, report={report}"
            );
            view.update(cx, |this, _| this.terminal.link.pause());
        }
    }
}

/// d01 (dc-r1r2/r2-4.2, r2-4.3): the focus moves while a key is held. Its
/// repeats and its release belong to the pane it was pressed in.
#[gpui::test]
fn a_held_key_does_not_follow_a_remote_focus_change(cx: &mut TestAppContext) {
    const PRESS: &str = "Press Char('c')/2";
    for report in [false, true] {
        for (name, change, lands) in [
            (
                "another client focuses p2",
                &[Say::Snapshot(P2, 8), Say::Surface(P2, 8)][..],
                P2,
            ),
            ("a popup opens", &[Say::Popup(P1, 7, "popup-1")], "popup-1"),
        ] {
            let what = format!("d01 {name}, report={report}");
            let mut bench = bench(cx, &[]);
            bench.say(&[Say::ReportAll(report)]);
            bench.poll();
            bench.key_down("ctrl-c", false);
            bench.key_down("ctrl-c", true);
            bench.say(change);
            bench.poll();
            assert_eq!(bench.typing_goes_to().as_deref(), Some(lands), "{what}");
            for _ in 0..2 {
                bench.key_down("ctrl-c", true);
            }
            bench.key_up("ctrl-c");
            let mut expected = vec![format!("{P1} {PRESS}"), format!("{P1} Repeat Char('c')/2")];
            assert_eq!(bench.received(), expected, "{what}: the held key went on");
            // A new press is meant for the pane that is shown.
            bench.key_down("ctrl-c", false);
            bench.key_up("ctrl-c");
            expected.push(format!("{lands} {PRESS}"));
            if report {
                expected.push(format!("{lands} Release Char('c')/2"));
            }
            assert_eq!(bench.received(), expected, "{what}: a fresh Ctrl-C");
        }
    }
    // The same pane after a gap in the frames: the key goes on repeating.
    let mut same = bench(cx, &[]);
    same.key_down("ctrl-c", false);
    same.list("w1:p5");
    same.say(&[Say::Snapshot(P1, 8)]);
    same.poll();
    assert_eq!(same.typing_goes_to(), None, "fixture: a gap");
    same.say(&[Say::Surface(P1, 8)]);
    same.poll();
    same.key_down("ctrl-c", true);
    assert_eq!(
        same.received(),
        [format!("{P1} {PRESS}"), format!("{P1} Repeat Char('c')/2")],
        "a repeat in the pane of its press"
    );
}

/// d01: the same when the owner shows another host under a held key.
#[gpui::test]
fn a_held_key_does_not_follow_a_host_switch(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, first) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, client));
    wait_frame(&view, cx, has_destination);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            key(this, "ctrl-c", false, window, cx);
            sentinel(this, "w1:p1");
        })
    });
    let press = |name| expected_key(ClientKeyCode::Char(name), 2, ClientKeyKind::Press, false);
    assert_eq!(receive(&first, "w1:p1"), [press('c')], "positive control");
    let (client, second) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("other");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    wait_frame(&view, cx, has_destination);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            key(this, "ctrl-c", true, window, cx);
            release(this, "ctrl-c", window, cx);
            key(this, "ctrl-a", false, window, cx);
            sentinel(this, "w1:p1");
        })
    });
    assert_eq!(
        receive(&second, "w1:p1"),
        [press('a')],
        "d01: a repeat reached the other host"
    );
}

#[gpui::test]
fn sh1_156_generation_change_closes_select_mode_before_new_input(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (old, old_wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, old));
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    let old_destination = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            let destination = this
                .terminal
                .input
                .destination
                .clone()
                .unwrap_or_else(|| panic!("destination"));
            select(this, true, window, cx);
            this.terminal.link.reset();
            this.terminal.live = Live::default();
            this.refresh_terminal_input();
            this.sync_handoff();
            assert!(
                !this.handoff.select_mode,
                "reconnect carried selection mode"
            );
            key(this, "ctrl-b", false, window, cx);
            destination
        })
    });
    let (new, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.terminal
            .link
            .install(this.terminal.link.generation, Ok(new));
    });
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            assert_ne!(
                this.terminal.input.destination.as_ref(),
                Some(&old_destination)
            );
            this.send_terminal(crate::terminal_input::GeneratedInput {
                destination: old_destination,
                event: ClientPaneInputEvent::TextCommit("stale-generation".into()),
            });
            key(this, "ctrl-a", false, window, cx);
            sentinel(this, "w1:p1");
        })
    });
    assert_eq!(
        receive(&wire, "w1:p1"),
        vec![expected_key(
            ClientKeyCode::Char('a'),
            2,
            ClientKeyKind::Press,
            false
        )]
    );
    assert!(!old_wire.try_iter().any(|m| matches!(
        m,
        ClientMessage::ClientShellPaneInput { .. } | ClientMessage::ClientShellPopupInput { .. }
    )));
    view.update(cx, |this, _| this.terminal.link.pause());
}

#[gpui::test]
fn sh1_156_response_before_projection_keeps_real_key_adapter_fenced(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, wire, release_projection) =
        mock_peer::connect_response_first().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, client));
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            this.navigate_board(
                "sandbox",
                crate::board::Target::Agent("w2:p2".into()),
                "boot-v1",
                this.terminal.link.generation,
            )
            .unwrap_or_else(|e| panic!("navigate: {e}"));
            key(this, "ctrl-b", false, window, cx);
        })
    });
    wait_frame(&view, cx, |this| {
        this.terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .completed_request
            .is_some()
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.terminal.navigating.is_some());
            key(this, "ctrl-c", false, window, cx);
        })
    });
    release_projection
        .send(())
        .unwrap_or_else(|e| panic!("release: {e}"));
    wait_frame(&view, cx, |this| {
        this.terminal.navigating.is_none()
            && this
                .terminal
                .live
                .snapshot
                .as_ref()
                .is_some_and(|s| s.focused_pane_id.as_deref() == Some("w2:p2"))
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            key(this, "ctrl-a", false, window, cx);
            key(this, "left", false, window, cx);
            sentinel(this, "w2:p2");
        })
    });
    assert_eq!(
        receive(&wire, "w2:p2"),
        vec![
            expected_key(ClientKeyCode::Char('a'), 2, ClientKeyKind::Press, false),
            expected_key(ClientKeyCode::Left, 0, ClientKeyKind::Press, false),
        ]
    );
    view.update(cx, |this, _| this.terminal.link.pause());
}
