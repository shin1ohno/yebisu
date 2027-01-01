use super::*;
use crate::{
    live::Live,
    mock_peer,
    navigation_order_tests::peer::{Say, bench},
};
use gpui::{AppContext, TestAppContext, px, size};
use sheprd_client::{ClientEvent, ConnectOptions, protocol::ClientMessage};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
// The catalog follows the host (Cmd on macOS and iOS, Ctrl-Shift on Linux and
// Windows), so tests name the macOS chord and bind what this host resolves it to.
fn bound(base: &'static str) -> Keystroke {
    Keystroke::parse(sheprd_commands::platform_default(base)).unwrap_or_else(|e| panic!("key {e}"))
}
// What UIKit delivers for that chord: it names a shifted symbol by its
// resulting character and clears Shift (see normalize_shortcut).
fn uikit_event(base: &'static str) -> Keystroke {
    let mut key = bound(base);
    normalize_shortcut(&mut key);
    key
}
fn terminal() -> TerminalView {
    let mut live = Live::default();
    live.connected = true;
    live.methods = vec!["tab.create".into(), "tab.focus".into(), "pane.split".into()];
    live.apply(ClientEvent::Snapshot(Arc::new(
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture {e}")),
    )));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(7))));
    TerminalView {
        live,
        open: true,
        ..Default::default()
    }
}
#[test]
fn catalog_uses_upstream_names_defaults_and_availability() {
    let t = terminal();
    for action in catalog(&t) {
        assert!(!action.label.starts_with("commands-"));
        assert!(!action.label.contains('$'));
        assert_eq!(action.shortcuts, action.info.default_shortcuts());
    }
    assert_eq!(
        shortcut(&t, &Actions::default(), &bound("cmd-t")),
        Some(Command::Tab)
    );
    assert!(
        catalog(&t)
            .iter()
            .any(|a| a.info.command == Command::TabNumber(1) && a.available)
    );
    assert!(
        catalog(&t)
            .iter()
            .any(|a| a.info.command == Command::TabNumber(2) && !a.available)
    );
    assert!(
        !catalog(&t)
            .iter()
            .any(|a| matches!(a.info.command, Command::ConvertToChat | Command::NewWindow))
    );
}
#[test]
fn shortcuts_leave_terminal_prefix_extra_modifiers_and_composition_alone() {
    let mut t = terminal();
    let mut state = Actions::default();
    for chord in [
        "ctrl-b",
        "ctrl-d",
        "ctrl-t",
        "ctrl-c",
        "alt-d",
        "ctrl-cmd-t",
        "cmd-alt-t",
        "cmd-shift-t",
        "cmd-9",
        "x",
    ] {
        assert_eq!(
            shortcut(
                &t,
                &state,
                &Keystroke::parse(chord).unwrap_or_else(|e| panic!("key {e}"))
            ),
            None,
            "{chord}"
        );
    }
    let key = bound("cmd-d");
    assert_eq!(shortcut(&t, &state, &key), Some(Command::SplitRight));
    t.input.options.command_control = true;
    state.terminal_priority = true;
    assert_eq!(shortcut(&t, &state, &key), None);
    state.terminal_priority = false;
    assert_eq!(shortcut(&t, &state, &key), Some(Command::SplitRight));
    t.input.composition.text = "かな".into();
    assert_eq!(shortcut(&t, &state, &key), None);
    t.input.composition.text.clear();
    t.open = false;
    assert_eq!(shortcut(&t, &state, &key), None);
}
fn ready(view: &gpui::Entity<Smoke>, cx: &mut TestAppContext) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.live.surface.is_some() && this.terminal.navigating.is_none()
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "peer timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[gpui::test]
fn tab_and_pane_commands_fence_focus_resize_and_input_before_api_reply(cx: &mut TestAppContext) {
    for (command, method) in [
        (Command::Tab, "tab.create"),
        (Command::SplitRight, "pane.split"),
    ] {
        let view = cx.new(Smoke::new);
        let (client, receipts, release) =
            mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer {e}"));
        view.update(cx, |this, _| {
            this.select_host("sandbox");
            let g = this.terminal.link.reset();
            this.terminal.link.install(g, Ok(client));
        });
        ready(&view, cx);
        view.update(cx, |this, _| assert!(this.run_action(command).is_ok()));
        let message = receipts
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("wire {e}"));
        let ClientMessage::ClientShellEndpointRequest { request, .. } = message else {
            panic!("not API")
        };
        let value: serde_json::Value =
            serde_json::from_str(&request).unwrap_or_else(|e| panic!("json {e}"));
        assert_eq!(value["method"], method);
        assert_eq!(value["params"]["focus"], true);
        view.update(cx, |this, _| {
            let t = &mut this.terminal;
            let mut changed = snapshot(&t.live)
                .cloned()
                .unwrap_or_else(|| panic!("snapshot"));
            changed.revision += 1;
            // A newer coherent snapshot is not the command's response.
            t.live.apply(ClientEvent::Snapshot(Arc::new(changed)));
            crate::board::finish_navigation(t);
            assert!(t.navigating.is_some());
            t.resize_if_ready(ConnectOptions::default());
            assert!(t.size.is_none());
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            assert!(this.terminal.input.commit("must not replay").is_none());
            this.terminal.input.mark("旧かな", None);
            assert!(this.terminal.input.composition.text.is_empty());
            this.flush_terminal();
            assert!(this.run_action(Command::Tab).is_err());
            let g = this.terminal.link.generation;
            assert!(this.focus_tab("sandbox", "w1:t1", "boot-v1", g).is_err());
            assert!(
                this.navigate_board("sandbox", Target::Agent("w1:p1".into()), "boot-v1", g)
                    .is_err()
            );
        });
        assert!(
            receipts.recv_timeout(Duration::from_millis(120)).is_err(),
            "focus/resize/input escaped barrier"
        );
        release.send(()).unwrap_or_else(|e| panic!("release {e}"));
        ready(&view, cx);
        view.update(cx, |this, _| {
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            assert!(this.terminal.input.next().is_none());
            assert!(this.terminal.input.commit("fresh").is_some());
            assert_ne!(
                snapshot(&this.terminal.live).and_then(|s| s.focused_pane_id.as_deref()),
                Some("w1:p1")
            );
            this.terminal.resize_if_ready(ConnectOptions::default());
            assert!(this.terminal.size.is_some());
        });
        assert!(matches!(
            receipts.recv_timeout(Duration::from_secs(30)),
            Ok(ClientMessage::ClientShellResize { .. })
        ));
    }
}
/// dc-p7/7.3: the iPad turns while the host has not answered New tab or Split
/// right. The size of the new orientation is sent once the answer is here.
#[gpui::test]
fn the_size_follows_a_command_that_was_answered_after_a_turn(cx: &mut TestAppContext) {
    for (button, new_pane, frame_first) in [
        ("shell-new-tab", "w1:p4", true),
        ("shell-new-tab", "w1:p4", false),
        ("shell-split", "w1:p5", true),
        ("shell-split", "w1:p5", false),
    ] {
        let what = format!("dc-p7/7.3 {button}, frame first: {frame_first}");
        let mut bench = bench(cx, &[]);
        bench.cx.simulate_resize(size(px(1376.), px(1032.)));
        bench.poll();
        bench.received();
        let landscape = bench.size().unwrap_or_else(|| panic!("landscape size"));
        bench.say(&[Say::Surface("w1:p1", 7)]);
        bench.poll();
        assert_eq!(bench.typing_goes_to().as_deref(), Some("w1:p1"), "fixture");
        bench.click(button);
        bench.requested(1);
        bench.cx.simulate_resize(size(px(1032.), px(1376.)));
        bench.poll();
        for key in ["e", "ctrl-c"] {
            bench.type_key(key);
        }
        bench.click("shell-tab-0");
        assert_eq!(bench.requests.len(), 1, "{what}: a second command");
        // The command also waits for its frame, so the answer alone may not
        // leave the size behind either.
        let frame = [Say::Snapshot(new_pane, 8), Say::Surface(new_pane, 8)];
        if frame_first {
            bench.say(&[frame[0], frame[1], Say::Answer]);
        } else {
            bench.say(&[Say::Answer]);
            bench.poll();
            bench.say(&frame);
        }
        bench.poll();
        bench.received();
        // The grid of the window as it is now, from the drawn geometry.
        let grid = bench.with(|this, _, _| {
            let geometry = &this.terminal.geometry;
            let cells = |length: gpui::Pixels, cell: f32| (f32::from(length) / cell) as u16;
            (
                cells(geometry.grid.size.width, geometry.cell_width),
                cells(geometry.grid.size.height, geometry.cell_height),
            )
        });
        assert!(
            grid.0 < landscape.0 && grid.1 > landscape.1,
            "fixture: {grid:?} is not portrait after {landscape:?}"
        );
        assert_eq!(bench.size(), Some(grid), "{what}: the size sent last");
        // The host answers with a frame of that size, and it is shown.
        bench.say(&[Say::Surface(new_pane, 8)]);
        bench.poll();
        let shown = bench.with(|this, _, _| {
            let surface = this.terminal.live.surface.as_ref();
            surface.map(|surface| (surface.frame.width, surface.frame.height))
        });
        assert_eq!(shown, Some(grid), "{what}: the shown geometry");
        bench.type_key("l");
        assert_eq!(
            bench.received(),
            [format!("{new_pane} l")],
            "{what}: only what was typed after the answer"
        );
    }
}
#[gpui::test]
fn stale_tab_and_unimplemented_action_send_nothing(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let (client, receipts) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer {e}"));
    view.update(cx, |this, _| {
        this.select_host("sandbox");
        let g = this.terminal.link.reset();
        this.terminal.link.install(g, Ok(client));
    });
    ready(&view, cx);
    view.update(cx, |this, _| {
        let g = this.terminal.link.generation;
        assert!(this.focus_tab("old-host", "w1:t1", "boot-v1", g).is_err());
        assert!(this.focus_tab("sandbox", "w1:t1", "old-boot", g).is_err());
        assert!(
            this.focus_tab("sandbox", "w1:t1", "boot-v1", g - 1)
                .is_err()
        );
        assert!(this.focus_tab("sandbox", "missing", "boot-v1", g).is_err());
        assert!(this.run_action(Command::ConvertToChat).is_err());
        assert!(this.run_action(Command::TabNumber(9)).is_err());
    });
    assert!(receipts.recv_timeout(Duration::from_millis(100)).is_err());
}

#[gpui::test]
fn real_key_adapter_runs_once_and_releases_without_terminal_input(cx: &mut TestAppContext) {
    use gpui::{KeyDownEvent, KeyUpEvent};
    for (base, method) in [
        ("cmd-t", "tab.create"),
        ("cmd-shift-[", "tab.focus"),
        ("cmd-shift-]", "tab.focus"),
    ] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let (client, receipts, release) =
            mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer {e}"));
        view.update(cx, |this, _| {
            this.select_host("sandbox");
            let g = this.terminal.link.reset();
            this.terminal.link.install(g, Ok(client));
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.terminal.live.surface.is_some()
            }) {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                let keystroke = uikit_event(base);
                this.terminal_key_down(
                    &KeyDownEvent {
                        keystroke: keystroke.clone(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                assert!(this.terminal.navigating.is_some());
                this.terminal_key_down(
                    &KeyDownEvent {
                        keystroke: keystroke.clone(),
                        is_held: true,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                this.terminal_key_up(&KeyUpEvent { keystroke }, window, cx);
                assert!(this.actions.consumed.is_empty());
            })
        });
        loop {
            match receipts.recv_timeout(Duration::from_secs(30)) {
                Ok(ClientMessage::ClientShellEndpointRequest { request, .. }) => {
                    let request: serde_json::Value =
                        serde_json::from_str(&request).unwrap_or_else(|e| panic!("request {e}"));
                    assert_eq!(request["method"], method);
                    if method == "tab.focus" {
                        assert_eq!(request["params"]["tab_id"], "w1:t1");
                    }
                    break;
                }
                // The view publishes its size and claims geometry on focus.
                Ok(message) if is_layout_notification(&message) => {}
                other => panic!("unexpected wire event {other:?}"),
            }
        }
        assert!(receipts.recv_timeout(Duration::from_millis(100)).is_err());
        release.send(()).unwrap_or_else(|e| panic!("release {e}"));
    }
}
#[test]
fn command_barrier_requires_its_reply_and_rejection_is_visible() {
    for failure in [false, true] {
        let mut t = terminal();
        t.live.pending_request = Some("p7".into());
        t.navigating = Some(Navigation {
            boot: "boot-v1".into(),
            revision: 7,
            target: Target::Command,
            request: "p7".into(),
        });
        t.live.apply(ClientEvent::Response {
            request_id: "unrelated".into(),
            response: serde_json::json!({"result":{}}),
        });
        crate::board::finish_navigation(&mut t);
        assert!(t.navigating.is_some());
        t.live.apply(ClientEvent::Response {
            request_id: "p7".into(),
            response: if failure {
                serde_json::json!({"error":"denied"})
            } else {
                serde_json::json!({"result":{}})
            },
        });
        crate::board::finish_navigation(&mut t);
        assert!(t.navigating.is_none());
        if failure {
            assert!(t.live.refused.is_some_and(|why| why.contains("denied")));
        }
    }
}

// UIKit a573fb3 keymap.rs clears Shift for symbols, but keeps it for letters
// and named keys. Expected events below are platform constants, not parse().
// They are UIKit events carrying the Cmd modifier, which only the macOS and iOS
// catalog binds; Linux and Windows hosts bind Ctrl-Shift chords instead and
// never receive UIKit events, so the constants can only hold on macOS and iOS.
#[cfg(not(any(target_os = "linux", windows)))]
#[test]
fn uikit_shifted_symbol_shortcuts_match_real_events() {
    use gpui::Modifiers;
    let mut t = terminal();
    t.live
        .methods
        .extend(["pane.focus", "pane.zoom", "pane.close", "tab.close"].map(String::from));
    for (name, shift, alt, command) in [
        ("}", false, false, Command::NextTab),
        ("{", false, false, Command::PreviousTab),
        ("]", false, true, Command::NextPane),
        ("[", false, true, Command::PreviousPane),
        ("d", true, false, Command::SplitDown),
        ("p", true, false, Command::Palette),
        ("enter", true, false, Command::Zoom),
        ("w", true, false, Command::CloseTab),
    ] {
        let key = Keystroke {
            key: name.into(),
            key_char: None,
            modifiers: Modifiers {
                platform: true,
                shift,
                alt,
                ..Default::default()
            },
        };
        assert_eq!(
            shortcut(&t, &Actions::default(), &key),
            Some(command),
            "{name}"
        );
        let mut extra = key.clone();
        extra.modifiers.control = true;
        assert_eq!(shortcut(&t, &Actions::default(), &extra), None);
        let mut missing_command = key;
        missing_command.modifiers.platform = false;
        assert_eq!(shortcut(&t, &Actions::default(), &missing_command), None);
    }
}

#[gpui::test]
fn palette_escape_press_repeats_and_release_send_nothing(cx: &mut TestAppContext) {
    palette_escape_sequence(cx, false);
}

#[gpui::test]
fn palette_escape_fresh_press_recovers_after_release_lost_on_hosts(cx: &mut TestAppContext) {
    palette_escape_sequence(cx, true);
}

fn is_layout_notification(message: &ClientMessage) -> bool {
    matches!(
        message,
        ClientMessage::ClientShellResize { .. } | ClientMessage::ClientShellFocus { .. }
    )
}

fn assert_layout_notification(message: &ClientMessage) {
    assert!(
        is_layout_notification(message),
        "Escape leaked: {message:?}"
    );
}

#[test]
#[should_panic(expected = "Escape leaked: ClientShellPaneInput")]
fn palette_escape_wire_assertion_still_rejects_a_key_event() {
    use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};
    let message = ClientMessage::ClientShellPaneInput {
        pane_id: "w1:p1".into(),
        events: vec![ClientPaneInputEvent::Key {
            code: ClientKeyCode::Esc,
            modifiers: 0,
            kind: ClientKeyKind::Press,
            repeat_count: 1,
            shifted_codepoint: None,
            generated_text: None,
            tracks_release: false,
            physical_key_id: None,
            windows_record: None,
        }],
    };
    assert_layout_notification(&message);
}

fn palette_escape_sequence(cx: &mut TestAppContext, lose_release: bool) {
    use gpui::{KeyDownEvent, KeyUpEvent, Modifiers};
    for report_all in [false, true] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let (client, receipts) =
            mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer {e}"));
        view.update(cx, |this, _| {
            this.select_host("sandbox");
            let g = this.terminal.link.reset();
            this.terminal.link.install(g, Ok(client));
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.terminal.live.surface.is_some()
            }) {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.terminal
                    .link
                    .inbox
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .keyboard_report_all = report_all;
                this.terminal.size = None;
                this.refresh_terminal_input();
                assert!(this.terminal.input.ready);
                assert!(this.toggle_palette(window, cx).is_ok());
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let Some(field) = this
                    .actions
                    .palette
                    .session
                    .as_ref()
                    .map(|session| session.field.clone())
                else {
                    panic!("palette field missing")
                };
                let event = KeyDownEvent {
                    keystroke: Keystroke {
                        key: "escape".into(),
                        key_char: None,
                        modifiers: Modifiers::default(),
                    },
                    is_held: false,
                    prefer_character_input: false,
                };
                field.update(cx, |field, cx| field.key(&event, window, cx));
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let key = Keystroke {
                    key: "escape".into(),
                    key_char: None,
                    modifiers: Modifiers::default(),
                };
                assert!(!this.actions.palette.is_open());
                assert!(this.actions.consumed.contains("escape"));
                for _ in 0..3 {
                    this.terminal_key_down(
                        &KeyDownEvent {
                            keystroke: key.clone(),
                            is_held: true,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    assert!(!this.actions.palette.is_open());
                    assert!(this.actions.consumed.contains("escape"));
                }
                if lose_release {
                    // Mirror Hosts: blur, detach, then show setup. The terminal
                    // element's key-up callback is absent on that screen.
                    window.blur(cx);
                    this.terminal.input.detach();
                    this.board.selection = this.board.selection.wrapping_add(1);
                    this.terminal.open = false;
                    this.smoke_mode = false;
                    assert!(!this.terminal_focus.is_focused(window));
                    assert!(this.actions.consumed.contains("escape"));
                    // Release happens here on setup, without terminal_key_up.
                    this.select_host("sandbox");
                    assert!(this.terminal.open);
                    this.terminal_focus.focus(window, cx);
                    this.terminal.size = None;
                    this.refresh_terminal_input();
                } else {
                    this.terminal_key_up(
                        &KeyUpEvent {
                            keystroke: key.clone(),
                        },
                        window,
                        cx,
                    );
                    assert!(this.actions.consumed.is_empty());
                }
                assert!(this.terminal.input.next().is_none());
            })
        });
        let ready_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.refresh_terminal_input();
                this.terminal.input.ready
            }) {
                break;
            }
            assert!(
                Instant::now() < ready_deadline,
                "terminal did not reconnect after palette close"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        view.update(cx, |this, _| {
            if this.terminal.input.requires_gesture() {
                this.controlled_text_retirement();
            }
        });
        cx.run_until_parked();
        // The view may report size or focus; no semantic input may reach the wire.
        while let Ok(message) = receipts.recv_timeout(Duration::from_millis(120)) {
            assert_layout_notification(&message);
        }
        // A fresh press reaches the terminal even if setup swallowed its release.
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let key = Keystroke {
                    key: "escape".into(),
                    key_char: None,
                    modifiers: Modifiers::default(),
                };
                this.terminal_key_down(
                    &KeyDownEvent {
                        keystroke: key.clone(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                this.terminal_key_up(&KeyUpEvent { keystroke: key }, window, cx);
            })
        });
        // A layout notification can arrive after the drain, so skip those
        // messages while waiting for the fresh press (as real_key_adapter does).
        // The view only sends once its foreground work runs, so pump it while waiting.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            cx.run_until_parked();
            view.update(cx, |this, cx| this.poll_terminal(cx));
            match receipts.recv_timeout(Duration::from_millis(5)) {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {
                    continue;
                }
                Ok(ClientMessage::ClientShellPaneInput { events, .. }) => {
                    assert!(
                        matches!(
                            events.as_slice(),
                            [sheprd_client::protocol::ClientPaneInputEvent::Key {
                                kind: sheprd_client::protocol::ClientKeyKind::Press,
                                ..
                            }]
                        ),
                        "expected one Escape press, got {events:?}"
                    );
                    break;
                }
                Ok(message) if is_layout_notification(&message) => {}
                other => panic!("expected the fresh Escape press, got {other:?}"),
            }
        }
        // An Escape that leaked late would be a second press. Only the release of
        // the fresh press (report-all mode) and layout notifications may follow.
        while let Ok(message) = receipts.recv_timeout(Duration::from_millis(120)) {
            let release_only = |events: &[sheprd_client::protocol::ClientPaneInputEvent]| {
                events.iter().all(|event| {
                    matches!(
                        event,
                        sheprd_client::protocol::ClientPaneInputEvent::Key {
                            kind: sheprd_client::protocol::ClientKeyKind::Release,
                            ..
                        }
                    )
                })
            };
            assert!(
                match &message {
                    ClientMessage::ClientShellPaneInput { events, .. } => release_only(events),
                    _ => is_layout_notification(&message),
                },
                "Escape leaked: {message:?}"
            );
        }
    }
}
