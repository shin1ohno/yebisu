//! Connection controls and status use the production handlers, with private transports.
use crate::{
    app::Smoke,
    core::Command,
    core_mock::{Host, paste::Probe},
    discard_recovery_tests::*,
    mock_peer,
    navigation_order_tests::peer::{Bench, HOST, P2, Say, bench, click},
    terminal::InputTarget,
};
use gpui::{
    ClipboardItem, Context, Entity, EntityInputHandler, TestAppContext, VisualTestContext, Window,
};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::{atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

const MORE: &str = "shell-more";
const DETACH: &str = "shell-overflow-item-Detach (keeps terminals running)";

#[gpui::test]
fn sh1_156_reconnect_control_restores_focus_and_keys(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, _) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, client));
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            this.replace_and_mark_text_in_range(None, "discarded", None, window, cx);
            select(this, true, window, cx);
            window.blur(cx);
        })
    });
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.terminal.test_client = Some(client);
        this.connect_terminal(cx);
    });
    wait_frame(&view, cx, |this| {
        this.terminal.live.connected && this.terminal.test_client.is_none()
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            // Render must restore focus; the test never taps or manually focuses here.
            let _ = this.render_terminal(window, cx);
            assert!(
                this.terminal_focus.is_focused(window),
                "SH1-156 reconnect focus was not restored"
            );
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.sync_handoff();
            assert!(!this.handoff.select_mode);
            key(this, "ctrl-a", false, window, cx);
            this.replace_text_in_range(None, "discarded", window, cx);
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
    view.update(cx, |this, _| this.terminal.link.pause());
}

#[gpui::test]
fn sh1_156_core_detach_reattach_uses_new_destination_without_tap(cx: &mut TestAppContext) {
    for selected in [false, true] {
        let host = Host::default();
        let (first, second) = (Probe::default(), Probe::default());
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.update(|window, _| window.activate_window());
        let (backend, old_wire) = host
            .with_paste(false, first.clone())
            .unwrap_or_else(|e| panic!("peer: {e}"));
        view.update(cx, |this, cx| {
            this.select_host("private-core");
            this.connect_core_using(cx, move |_| Ok(backend));
        });
        wait_frame(&view, cx, has_destination);
        let old = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                prepare(this, window, cx);
                let old = this
                    .terminal
                    .input
                    .destination
                    .clone()
                    .unwrap_or_else(|| panic!("destination"));
                this.terminal.input.fresh_gesture();
                this.replace_and_mark_text_in_range(None, "discarded", None, window, cx);
                if selected {
                    select(this, true, window, cx);
                }
                old
            })
        });
        cx.run_until_parked();
        let closed = |probe: &Probe| probe.eof.load(Ordering::Acquire);
        assert!(!closed(&first), "s156/mx-3.4: closed before the Detach");
        click(cx, MORE);
        click(cx, DETACH);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !closed(&first) {
            assert!(
                Instant::now() < deadline,
                "s156/mx-3.4: the old peer connection is still open after the Detach"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                assert!(!this.handoff.select_mode);
                assert_eq!(
                    this.terminal_status(),
                    "Detached · tap Reconnect to reattach"
                );
                key(this, "ctrl-b", false, window, cx);
                this.replace_text_in_range(None, "discarded", window, cx);
            })
        });
        let (backend, wire) = host
            .with_paste(false, second.clone())
            .unwrap_or_else(|e| panic!("peer: {e}"));
        view.update(cx, |this, cx| {
            this.terminal.core_test_backend = Some(backend);
            this.connect_terminal(cx);
        });
        wait_frame(&view, cx, has_destination);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let _ = this.render_terminal(window, cx);
                assert!(this.terminal_focus.is_focused(window));
                this.terminal.size = None;
                this.refresh_terminal_input();
                assert_ne!(this.terminal.input.destination.as_ref(), Some(&old));
                // Exercise the P9 worker's fence too, bypassing the already-tested UI queue.
                let session = this
                    .terminal
                    .core
                    .as_ref()
                    .unwrap_or_else(|| panic!("session"));
                session
                    .send(Command::Input(
                        old,
                        ClientPaneInputEvent::TextCommit("stale".into()),
                    ))
                    .unwrap_or_else(|e| panic!("send: {e}"));
                key(this, "ctrl-a", false, window, cx);
                this.replace_text_in_range(None, "discarded", window, cx);
                key(this, "ctrl-e", false, window, cx); // FIFO end sentinel: byte 5.
            })
        });
        let mut bytes = Vec::new();
        while !bytes.ends_with(&[5]) {
            let (channel, part) = wire
                .recv_timeout(Duration::from_secs(5))
                .unwrap_or_else(|e| panic!("wire: {e}"));
            assert_eq!(channel, 1);
            bytes.extend(part);
        }
        assert_eq!(
            bytes,
            [1, 5],
            "no stale destination, discarded text or replay"
        );
        assert!(old_wire.try_iter().next().is_none());
        assert!(
            !closed(&second),
            "s156/mx-3.4: the new connection closed too"
        );
        view.update(cx, |this, _| {
            this.terminal.core.take();
        });
    }
}

/// Another Herdr 1 host that is connected behind the shown one.
fn connect_behind(bench: &mut Bench, host: &str) -> mpsc::Receiver<ClientMessage> {
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    bench.with(|this, _, _| {
        this.select_host(host);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    typing_reaches(&bench.view, bench.cx, "");
    bench.with(|this, _, _| this.select_host(HOST));
    typing_reaches(&bench.view, bench.cx, "");
    wire
}

/// Polls and draws until typed text would leave for a pane other than `left`,
/// and names it. A first draw or a split asks for a new size, whose frame is a
/// new destination, so it has to stay the same for some draws.
fn typing_reaches(view: &Entity<Smoke>, cx: &mut VisualTestContext, left: &str) -> String {
    let (mut pane, mut last, mut same) = (String::new(), None, 0);
    wait_update(view, cx, "no input destination", |this| {
        this.refresh_terminal_input();
        let now = this.terminal.input.destination.clone();
        if let Some(InputTarget::Pane(id)) = now.as_ref().map(|d| &d.target) {
            pane.clone_from(id);
        }
        let ready = this.terminal.input.ready && this.terminal.live.surface.is_some();
        same = if ready && pane != left && now == last {
            same + 1
        } else {
            0
        };
        last = now;
        same == 10
    });
    pane
}

fn assert_no_selection(view: &Entity<Smoke>, cx: &mut VisualTestContext, what: &str) {
    view.read_with(cx, |this, _| {
        assert!(!this.handoff.select_mode, "{what}: Select stayed on");
        assert!(this.handoff.selection.is_none(), "{what}: a range is left");
        assert!(!this.handoff.blocks_input(), "{what}: typing is blocked");
    });
}

/// s156/hw-7.19 to hw-7.21: `next` is committed without a KeyDown, as the
/// software keyboard does, because a key press ends an old selection itself.
#[gpui::test]
fn sh1_156_an_old_selection_blocks_nothing_after_a_change(cx: &mut TestAppContext) {
    for start in [Start::Select, Start::Range, Start::Drag] {
        for by_tap in [true, false] {
            let what = format!("s156/hw-7.19 {start:?}, pane change by a tap: {by_tap}");
            let mut bench = bench(cx, &[]);
            start.begin(&bench.view, bench.cx);
            if by_tap {
                bench.click("sidebar-agent-sandbox-w2:p2");
                bench.requested(1);
                bench.say(&[Say::Answer]);
            }
            bench.say(&[Say::Snapshot(P2, 8), Say::Surface(P2, 8)]);
            bench.poll();
            assert_no_selection(&bench.view, bench.cx, &what);
            bench.commit("next");
            assert_eq!(bench.received(), ["w2:p2 next"], "{what}");
        }
        for (item, reconnect) in [("s156/hw-7.20", false), ("s156/hw-7.21", true)] {
            let what = format!("{item} {start:?}");
            let mut bench = bench(cx, &[]);
            let wire = if reconnect {
                start.begin(&bench.view, bench.cx);
                bench.hang_up();
                let (client, wire) =
                    mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
                bench.with(|this, _, _| this.terminal.test_client = Some(client));
                bench.click("shell-status-reconnect");
                wire
            } else {
                let wire = connect_behind(&mut bench, "other");
                start.begin(&bench.view, bench.cx);
                bench.click("sidebar-host-other");
                wire
            };
            typing_reaches(&bench.view, bench.cx, "");
            assert_no_selection(&bench.view, bench.cx, &what);
            bench.commit("next");
            bench.with(|this, _, _| sentinel(this, "w1:p1"));
            assert_eq!(
                receive(&wire, "w1:p1"),
                [ClientPaneInputEvent::TextCommit("next".into())],
                "{what}"
            );
            assert!(
                bench.inputs.is_empty(),
                "{what}: the old connection got input"
            );
        }
    }
}

/// s156/hw-7.22, on Herdr 2: Detach from the ... menu, then Reconnect.
#[gpui::test]
fn sh1_156_an_old_selection_blocks_nothing_after_a_detach(cx: &mut TestAppContext) {
    for start in [Start::Select, Start::Range, Start::Drag] {
        let what = format!("s156/hw-7.22 {start:?}");
        let host = Host::default();
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.update(|window, _| window.activate_window());
        let (backend, old_wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        view.update(cx, |this, cx| {
            this.select_host("private-core");
            this.connect_core_using(cx, move |_| Ok(backend));
        });
        typing_reaches(&view, cx, "");
        start.begin(&view, cx);
        click(cx, MORE);
        click(cx, DETACH);
        let (backend, wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        view.update(cx, |this, _| {
            this.terminal.core_test_backend = Some(backend)
        });
        click(cx, "shell-status-reconnect");
        typing_reaches(&view, cx, "");
        assert_no_selection(&view, cx, &what);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.replace_text_in_range(None, "next", window, cx);
                key(this, "ctrl-e", false, window, cx);
            })
        });
        assert_eq!(core_input(&wire), b"next\x05", "{what}");
        assert!(
            old_wire.try_iter().next().is_none(),
            "{what}: old connection"
        );
        view.update(cx, |this, _| {
            this.terminal.core.take();
        });
    }
}

/// The bytes the Herdr 2 peer received on every channel, up to Ctrl-E.
fn core_input(wire: &CoreWire) -> Vec<u8> {
    let mut bytes = Vec::new();
    while !bytes.ends_with(&[5]) {
        let (_, part) = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"));
        bytes.extend(part);
    }
    bytes
}

/// s156/hw-10.4, hw-10.5: a text paste is still being prepared and Ctrl-A
/// waits behind it when the owner moves to another pane.
#[gpui::test]
fn sh1_156_a_paste_and_its_held_key_do_not_follow_a_switch(cx: &mut TestAppContext) {
    for shown_first in [false, true] {
        let what = format!("s156/hw-10.4 hw-10.5, prepared after p2 is shown: {shown_first}");
        let mut bench = bench(cx, &[]);
        let (gate, control) = crate::handoff::AsyncPublicationGate::new();
        let mut control = Some(control);
        let mut finish_preparing = || {
            if let Some(control) = control.take() {
                control.release();
            }
        };
        let prepared = bench.cx.background_executor.spawn(gate);
        bench.with(|this, _, cx| {
            this.handoff.completion_gate = Some(prepared);
            cx.write_to_clipboard(ClipboardItem::new_string("old paste".into()));
        });
        bench.key_down("cmd-v", false);
        bench.key_up("cmd-v");
        bench.key_down("ctrl-a", false);
        bench.key_up("ctrl-a");
        bench.with(|this, _, _| {
            assert!(this.handoff.preparing, "fixture: the paste is held");
            assert_eq!(this.handoff.held.len(), 1, "fixture: Ctrl-A waits");
        });
        bench.click("sidebar-agent-sandbox-w2:p2");
        bench.requested(1);
        if !shown_first {
            finish_preparing();
            bench.cx.run_until_parked();
        }
        bench.say(&[Say::Answer, Say::Snapshot(P2, 8), Say::Surface(P2, 8)]);
        bench.poll();
        assert_eq!(bench.typing_goes_to().as_deref(), Some(P2), "{what}");
        finish_preparing();
        bench.wait("the paste worker ended", |bench| {
            bench.poll();
            bench.with(|this, _, _| this.handoff.workers == 0)
        });
        bench.commit("fresh");
        assert_eq!(bench.received(), ["w2:p2 fresh"], "{what}");
    }
}

type CoreWire = mpsc::Receiver<(u32, Vec<u8>)>;

/// A window on a Herdr 2 peer, the pane it shows and what the peer receives.
fn core_window(
    cx: &mut TestAppContext,
) -> (Entity<Smoke>, &mut VisualTestContext, CoreWire, String) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    let (backend, wire) = Host::default()
        .recorded(false)
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let first = typing_reaches(&view, cx, "");
    (view, cx, wire, first)
}

fn core_commit(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |this, window, cx| {
        this.terminal_focus.focus(window, cx);
        this.replace_text_in_range(None, text, window, cx);
    });
}

/// Does `act` while the worker answers nothing, as a slow host would.
fn while_the_core_waits(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>),
) {
    let (entered, arrived) = mpsc::sync_channel(1);
    let (release, resume) = mpsc::sync_channel(1);
    view.update_in(cx, |this, window, cx| {
        let gate = crate::handoff::PublicationGate {
            entered,
            release: resume,
        };
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("core"))
            .send(Command::PauseInput(gate))
            .unwrap_or_else(|e| panic!("pause: {e}"));
        arrived
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("pause: {e}"));
        act(this, window, cx);
    });
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
}

/// What every pane of the Herdr 2 peer received up to the text `fresh`.
fn until_fresh(wire: &CoreWire) -> Vec<Vec<u8>> {
    let mut received = std::collections::BTreeMap::<u32, Vec<u8>>::new();
    while !received.values().any(|bytes| bytes.ends_with(b"fresh")) {
        let (channel, part) = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"));
        received.entry(channel).or_default().extend(part);
    }
    let mut received = received.into_values().collect::<Vec<_>>();
    received.sort();
    received
}

/// The same on Herdr 2, where paste, key and switch wait in the worker's queue.
#[gpui::test]
fn sh1_156_a_core_paste_and_its_key_do_not_follow_a_switch(cx: &mut TestAppContext) {
    let (view, cx, wire, first) = core_window(cx);
    view.update(cx, |this, _| this.core_command(Command::Split));
    let second = typing_reaches(&view, cx, &first);
    core_commit(&view, cx, "before");
    cx.write_to_clipboard(ClipboardItem::new_string("old paste".into()));
    while_the_core_waits(&view, cx, |this, window, cx| {
        key(this, "cmd-v", false, window, cx);
        key(this, "ctrl-a", false, window, cx);
        this.core_command(Command::Focus(0));
    });
    assert_eq!(typing_reaches(&view, cx, &second), first);
    core_commit(&view, cx, "fresh");
    assert_eq!(
        until_fresh(&wire),
        [b"before".to_vec(), b"fresh".to_vec()],
        "s156/hw-10.4 hw-10.5 on Herdr 2: old pane, new pane"
    );
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

/// s156/d1-3.1, s156/hw-5.1 on Herdr 2: text and a key typed while a tab or
/// pane command waits in the worker reach neither the old nor the new pane.
#[gpui::test]
fn sh1_156_input_behind_a_waiting_core_command_arrives_nowhere(cx: &mut TestAppContext) {
    for (name, command) in [
        ("Split", Command::Split),
        ("New tab", Command::NewTab),
        ("Focus the first pane", Command::Focus(0)),
    ] {
        let (view, cx, wire, mut old) = core_window(cx);
        if matches!(command, Command::Focus(_)) {
            view.update(cx, |this, _| this.core_command(Command::Split));
            old = typing_reaches(&view, cx, &old);
        }
        core_commit(&view, cx, "before");
        while_the_core_waits(&view, cx, |this, window, cx| {
            this.core_command(command);
            this.terminal_focus.focus(window, cx);
            this.replace_text_in_range(None, "early", window, cx);
            key(this, "ctrl-b", false, window, cx);
        });
        typing_reaches(&view, cx, &old);
        core_commit(&view, cx, "fresh");
        assert_eq!(
            until_fresh(&wire),
            [b"before".to_vec(), b"fresh".to_vec()],
            "s156/d1-3.1 s156/hw-5.1 {name} on Herdr 2: old pane, new pane"
        );
        view.update(cx, |this, _| {
            this.terminal.core.take();
        });
    }
}

#[gpui::test]
fn sh1_156_status_and_highlight_variant_follow_input_gate(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
        view.update(cx, |this, _| install(this, client));
        wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                prepare(this, window, cx);
                this.handoff.keep_highlight_on_key = keep;
                this.replace_and_mark_text_in_range(None, "discarded", None, window, cx);
                select(this, true, window, cx);
                assert!(
                    this.handoff.blocks_input(),
                    "SH1-156 selection status reason missing"
                );
                key(this, "ctrl-a", false, window, cx);
                assert_eq!(this.handoff.selection.is_some(), keep);
                assert!(!this.handoff.blocks_input());
                assert!(this.terminal_status().starts_with("Text input paused"));
                // Marked/commit callbacks remain fenced even with a passive highlight.
                this.replace_and_mark_text_in_range(None, "discarded", None, window, cx);
                this.replace_text_in_range(None, "discarded", window, cx);
                assert!(this.terminal.input.composition.text.is_empty());
                if keep {
                    this.copy_selection(cx);
                    assert_eq!(this.handoff.clipboard_writes, 1);
                }
                // A real discard must keep its reason. The pristine-connection
                // D1 test checks normal status without replacing input state.
                assert!(this.terminal_status().starts_with("Text input paused"));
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
        view.update(cx, |this, _| this.terminal.link.pause());
    }
}

#[gpui::test]
fn sh1_156_terminal_key_keeps_existing_paste_fifo(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, client));
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    cx.write_to_clipboard(ClipboardItem::new_string("ordered-paste".into()));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            this.start_paste(false, cx);
            assert!(this.handoff.preparing);
            key(this, "ctrl-a", false, window, cx);
            assert!(this.handoff.preparing, "key cancelled the reserved paste");
        })
    });
    wait_frame(&view, cx, |this| !this.handoff.preparing);
    let mut first_flush = true;
    wait_update(
        &view,
        cx,
        "drain size-held inputs before sentinel",
        |this| {
            if !std::mem::take(&mut first_flush) {
                return try_sentinel(this, "w1:p1");
            }
            // Reproduce the hosted assertion's preconditions independently of reader timing.
            let inbox = this.terminal.link.inbox.clone();
            let publishing = inbox.lock().unwrap_or_else(|err| panic!("inbox: {err}"));
            let surface = publishing
                .surface
                .as_ref()
                .unwrap_or_else(|| panic!("surface"));
            let size = sheprd_client::ConnectOptions {
                surface_size: sheprd_client::protocol::ClientSurfaceSize {
                    cols: surface.frame.width + 1,
                    rows: surface.frame.height,
                },
                cell_width_px: 8,
                cell_height_px: 18,
            };
            this.terminal
                .input
                .sync(&publishing, this.terminal.link.generation, Some(size));
            assert!(
                this.terminal.input.destination.is_some(),
                "resize lost the destination"
            );
            assert!(
                !this.terminal.input.ready,
                "the resize should still be pending"
            );
            assert!(
                !try_sentinel(this, "w1:p1"),
                "a busy inbox must leave the fence pending"
            );
            false
        },
    );
    assert_eq!(
        receive(&wire, "w1:p1"),
        vec![
            ClientPaneInputEvent::Paste("ordered-paste".into()),
            expected_key(ClientKeyCode::Char('a'), 2, ClientKeyKind::Press, false),
        ]
    );
    view.update(cx, |this, _| this.terminal.link.pause());
}
