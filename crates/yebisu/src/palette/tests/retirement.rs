#![cfg(any())] // PORTING: not adapted to the input port yet
use crate::app::Smoke;
use gpui::{Bounds, ElementInputHandler, EntityInputHandler, InputHandler, TestAppContext};
use std::time::{Duration, Instant};

#[gpui::test]
fn offline_and_pending_reopen_keep_fence_and_reject_old_client(cx: &mut TestAppContext) {
    use crate::board::{Navigation, Target};
    use std::sync::atomic::Ordering;
    for core in [false, true] {
        for offline in [false, true] {
            let (view, cx, wire) = super::support::connected(cx, core);
            cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    if offline {
                        this.terminal.live.connected = false;
                        let Ok(mut inbox) = this.terminal.link.inbox.try_lock() else {
                            panic!("inbox busy")
                        };
                        inbox.connected = false;
                    } else {
                        this.terminal.navigating = Some(Navigation {
                            boot: "held".into(),
                            revision: 1,
                            target: Target::Command,
                            request: "held".into(),
                        });
                    }
                    assert!(this.toggle_palette(window, cx).is_ok());
                });
            });
            cx.run_until_parked();
            let old = cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    let Some(old) = this
                        .actions
                        .palette
                        .session
                        .as_ref()
                        .map(|session| session.field.clone())
                    else {
                        panic!("missing first field")
                    };
                    this.close_palette(window, cx);
                    assert!(
                        this.terminal.input.requires_gesture(),
                        "close must fence terminal"
                    );
                    assert!(
                        this.toggle_palette(window, cx).is_ok(),
                        "local reopen refused core={core} offline={offline}"
                    );
                    let Some(session) = this.actions.palette.session.as_ref() else {
                        panic!("missing successor")
                    };
                    assert!(!session.native_ready.load(Ordering::Acquire));
                    old
                })
            });
            cx.update(|window, cx| {
                let mut handler = ElementInputHandler::new(Bounds::default(), old.clone());
                assert!(
                    !handler.accepts_text_input(window, cx),
                    "old client accepted"
                );
                handler.replace_text_in_range(None, "stale-client", window, cx);
                let Some(successor) = view
                    .read(cx)
                    .actions
                    .palette
                    .session
                    .as_ref()
                    .map(|session| session.field.clone())
                else {
                    panic!("missing successor")
                };
                let mut pending = ElementInputHandler::new(Bounds::default(), successor.clone());
                pending.replace_text_in_range(None, "stale-through-successor", window, cx);
                assert_eq!(
                    successor.read(cx).input.text,
                    "",
                    "pending successor accepted old callback"
                );
                view.update(cx, |this, _| {
                    assert!(this.terminal.input.requires_gesture());
                    let Some(ticket) = this.begin_text_retirement(38) else {
                        panic!("missing local retirement ticket")
                    };
                    assert!(this.prepare_text_retirement(&ticket));
                    let selection = this.board.selection;
                    this.board.selection = selection.wrapping_add(1);
                    assert!(
                        !this.acknowledge_text_retirement(&ticket),
                        "stale local owner accepted"
                    );
                    this.board.selection = selection;
                    this.controlled_text_retirement();
                    assert!(
                        this.terminal.input.requires_gesture(),
                        "local retirement cleared terminal fence"
                    );
                    assert!(this.actions.palette.retiring.is_none());
                });
                assert!(
                    !handler.accepts_text_input(window, cx),
                    "old client revived after acknowledgement"
                );
                handler.replace_text_in_range(None, "stale-client", window, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(state["open"], true, "{state}");
                assert_eq!(state["session"], state["painted_session"], "{state}");
                assert_eq!(state["field_focused"], true, "{state}");
                assert!(view.read(cx).terminal.input.requires_gesture());
            });
            cx.simulate_input("local-only");
            cx.run_until_parked();
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(
                    state["query"], "local-only",
                    "successor cannot edit: {state}"
                );
            });
            assert!(!wire.observed_contains("stale-client"));
            assert!(!wire.observed_contains("local-only"));
        }
    }
}

#[gpui::test]
fn stale_ticket_is_rejected_by_native_retirement_callbacks(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _) = super::support::connected(cx, core);
        view.update(cx, |this, _| {
            this.terminal.input.fence();
            let host = this.terminal.reconnect.target.clone();
            let Some(stale) = this.begin_text_retirement(70) else {
                panic!("no retirement ticket for prepare")
            };
            this.terminal.reconnect.target.push_str("-other");
            assert!(
                !this.prepare_text_retirement(&stale),
                "stale prepare accepted"
            );
            assert!(this.terminal.input.requires_gesture());
            this.terminal.reconnect.target = host.clone();

            let Some(stale) = this.begin_text_retirement(71) else {
                panic!("no retirement ticket for acknowledgement")
            };
            assert!(
                this.prepare_text_retirement(&stale),
                "current prepare refused"
            );
            this.terminal.reconnect.target.push_str("-other");
            assert!(
                !this.acknowledge_text_retirement(&stale),
                "stale acknowledgement accepted"
            );
            assert!(this.terminal.input.requires_gesture());
            this.terminal.reconnect.target = host;
        });
    }
}

#[gpui::test]
fn retired_field_rejects_callbacks_until_owner_acknowledges(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let Ok((client, wire)) = crate::mock_peer::connect_recorded(1) else {
        panic!("peer unavailable")
    };
    view.update(cx, |this, _| {
        this.select_host("sandbox");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    cx.update(|window, _| window.activate_window());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        let ready = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.size = None;
            this.sync_input(None, cx);
            this.terminal.live.connected && this.terminal.at_size()
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "terminal readiness timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    let field = cx.update(|window, cx| {
        let field = view.update(cx, |this, cx| {
            this.input_port.focus.focus(window, cx);
            assert!(this.toggle_palette(window, cx).is_ok());
            let Some(field) = this
                .actions
                .palette
                .session
                .as_ref()
                .map(|session| session.field.clone())
            else {
                panic!("field missing")
            };
            this.terminal.size = None;
            this.close_palette(window, cx);
            assert!(this.terminal.input.requires_gesture());
            field
        });
        let mut handler = ElementInputHandler::new(Bounds::default(), field.clone());
        assert!(!handler.accepts_text_input(window, cx));
        handler.replace_and_mark_text_in_range(None, "late", None, window, cx);
        assert!(view.read(cx).terminal.input.composition.text.is_empty());
        for change in 0..3 {
            view.update(cx, |this, _| {
                let Some(ticket) = this.begin_text_retirement(30 + change) else {
                    panic!("no retirement owner for changed host")
                };
                let host = this.terminal.reconnect.target.clone();
                let generation = this.terminal.link.generation;
                let destination = this.terminal.input.destination.clone();
                match change {
                    0 => this.terminal.reconnect.target.push_str("-other"),
                    1 => this.terminal.link.generation = generation.wrapping_add(1),
                    _ => this.terminal.input.destination = None,
                }
                assert!(!this.complete_text_retirement(&ticket, 30 + change, 31 + change));
                assert!(this.terminal.input.requires_gesture());
                this.terminal.reconnect.target = host;
                this.terminal.link.generation = generation;
                this.terminal.input.destination = destination;
            });
            assert!(!handler.accepts_text_input(window, cx));
            handler.replace_text_in_range(None, "stale-owner", window, cx);
            assert!(view.read(cx).terminal.input.composition.text.is_empty());
        }
        view.update(cx, |this, _| {
            let Some(ticket) = this.begin_text_retirement(40) else {
                panic!("no retirement owner")
            };
            let selection = this.board.selection;
            this.board.selection = selection.wrapping_add(1);
            assert!(!this.complete_text_retirement(&ticket, 40, 41), "stale selection acknowledged");
            assert!(this.terminal.input.requires_gesture());
            this.board.selection = selection;
            let Some(current) = this.begin_text_retirement(42) else { panic!("no current retirement owner") };
            assert!(this.complete_text_retirement(&current, 42, 43));
        });
        let details = {
            let state = view.read(cx);
            let Some(retiring) = state.actions.palette.retiring.as_ref() else {
                panic!("retiring session disappeared");
            };
            format!("frame={:?}/{} owner={:?}/{:?} reason={:?} fenced={} focus={} active={} modal={} find={} native={} ready={}", retiring.retirement_frame, state.actions.palette.frames, retiring.owner, state.palette_owner(), state.retirement.reason, state.terminal.input.requires_gesture(), state.terminal_has_keys(), window.is_window_active(), state.input_modal(), state.find.is_some(), state.native_field_open(), state.terminal.at_size())
        };
        assert!(handler.accepts_text_input(window, cx), "{details}");
        view.update(cx, |this, _| this.terminal.reconnect.target.push_str("-stale"));
        assert!(!handler.accepts_text_input(window, cx), "old client followed a changed owner");
        handler.replace_text_in_range(None, "wrong-host", window, cx);
        assert!(view.read(cx).terminal.input.composition.text.is_empty());
        view.update(cx, |this, _| {
            this.terminal.reconnect.target.truncate(this.terminal.reconnect.target.len() - "-stale".len());
        });
        assert!(handler.accepts_text_input(window, cx));
        handler.replace_and_mark_text_in_range(None, "accepted", None, window, cx);
        assert_eq!(view.read(cx).terminal.input.composition.text, "accepted");
        handler.replace_text_in_range(None, "accepted", window, cx);
        field
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let before = view.read(cx).terminal.input.composition.text.clone();
        let mut handler = ElementInputHandler::new(Bounds::default(), field);
        assert!(!handler.accepts_text_input(window, cx));
        handler.replace_and_mark_text_in_range(None, "stale", None, window, cx);
        handler.replace_text_in_range(None, "stale", window, cx);
        assert_eq!(view.read(cx).terminal.input.composition.text, before);
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.sync_input(None, cx);
            assert!(
                this.terminal.at_size(),
                "terminal input not ready for fence"
            );
            this.replace_text_in_range(None, "after-draw", window, cx);
        });
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut commits = Vec::new();
    while Instant::now() < deadline {
        match wire.recv_timeout(Duration::from_millis(50)) {
            Ok(sheprd_client::protocol::ClientMessage::ClientShellPaneInput { events, .. }) => {
                for event in events {
                    if let sheprd_client::protocol::ClientPaneInputEvent::TextCommit(text) = event {
                        commits.push(text);
                    }
                }
                if commits.iter().any(|text| text == "after-draw") {
                    break;
                }
            }
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert_eq!(
        commits,
        ["accepted", "after-draw"],
        "the peer must receive the acknowledged callback and later fence exactly once"
    );
}

/// Hosted P12 at 28c850b: the peer dropped while the palette was open. The
/// owner check closed it, as it must, but the retiring session kept the
/// connected destination and every offline reopen was refused, so the overflow
/// entry never painted a palette until reconnect.
#[gpui::test]
fn disconnect_then_overflow_reopen_paints_a_fenced_palette(cx: &mut TestAppContext) {
    use crate::palette::Entry;
    use sheprd_client::ClientEvent;
    for core in [false, true] {
        let (view, cx, wire, close) = super::support::connected_closable(cx, core);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                assert!(
                    this.toggle_palette_from(window, cx, Entry::Overflow)
                        .is_ok()
                );
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = view.read(cx).palette_qa(window);
            assert_eq!(state["session"], state["painted_session"], "{state}");
        });
        // Each host's own report of a lost peer: the Herdr 1 reader applies
        // `Disconnected` (link.rs); the Herdr 2 peer closes its socket and
        // the stopped worker clears `connected` (core.rs). Hosted CI at
        // 0b85922: a lost peer written into the Herdr 2 inbox was replaced by
        // the still-running worker's next publication, so it never arrived.
        if let Some(close) = &close {
            close.store(true, std::sync::atomic::Ordering::Release);
        } else {
            view.update(cx, |this, _| {
                let Ok(mut inbox) = this.terminal.link.inbox.lock() else {
                    panic!("inbox poisoned")
                };
                inbox.apply(ClientEvent::Disconnected {
                    reason: "socket closed".into(),
                    ssh: None,
                });
            });
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            view.update(cx, |this, cx| this.poll_terminal(cx));
            cx.run_until_parked();
            if !view.read_with(cx, |this, _| this.terminal.live.connected) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "core={core}: the lost peer never reached the view"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.update(|window, cx| {
            let this = view.read(cx);
            let state = this.palette_qa(window);
            assert!(
                !this.terminal.live.connected,
                "core={core}: still connected"
            );
            assert_eq!(
                state["open"], false,
                "core={core}: owner change kept it: {state}"
            );
        });
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                assert!(
                    this.toggle_palette_from(window, cx, Entry::Overflow)
                        .is_ok(),
                    "core={core}: offline overflow reopen refused"
                );
                assert!(
                    this.terminal.input.requires_gesture(),
                    "reopen cleared fence"
                );
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = view.read(cx).palette_qa(window);
            assert_eq!(state["open"], true, "core={core}: {state}");
            assert_eq!(state["entry"], "Overflow", "{state}");
            assert_eq!(
                state["session"], state["painted_session"],
                "core={core}: {state}"
            );
            assert_eq!(state["field_focused"], true, "core={core}: {state}");
        });
        view.update(cx, |this, _| this.controlled_text_retirement());
        cx.simulate_input("offline-reopen");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let this = view.read(cx);
            let state = this.palette_qa(window);
            assert_eq!(state["query"], "offline-reopen", "core={core}: {state}");
            assert!(this.terminal.input.requires_gesture());
        });
        assert!(!wire.observed_contains("offline-reopen"));
    }
}

#[test]
fn reopen_admits_only_the_same_owner_or_its_lost_destination() {
    use crate::{palette::Owner, terminal::InputTarget, terminal_input::Destination};
    let destination = Destination {
        generation: 1,
        epoch: 1,
        boot: "boot-v1".into(),
        target: InputTarget::Pane("w1:p1".into()),
    };
    let retired = Owner {
        host: "sandbox".into(),
        generation: 1,
        boot: Some("boot-v1".into()),
        selection: 1,
        destination: Some(destination.clone()),
    };
    let offline = Owner {
        destination: None,
        ..retired.clone()
    };
    assert!(retired.admits_reopen(&retired));
    assert!(retired.admits_reopen(&offline), "lost destination refused");
    let other = Destination {
        target: InputTarget::Pane("w1:p2".into()),
        ..destination
    };
    for current in [
        Owner {
            destination: Some(other),
            ..retired.clone()
        },
        Owner {
            host: "elsewhere".into(),
            ..offline.clone()
        },
        Owner {
            generation: 2,
            ..offline.clone()
        },
        Owner {
            boot: Some("boot-v2".into()),
            ..offline.clone()
        },
        Owner {
            selection: 2,
            ..offline.clone()
        },
    ] {
        assert!(!retired.admits_reopen(&current), "admitted {current:?}");
    }
}
