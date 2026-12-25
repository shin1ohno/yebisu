use super::*;
use crate::{app::Smoke, live::Live};
use gpui::{
    AppContext, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
};
use std::time::{Duration, Instant};

#[track_caller]
fn wait_frame(view: &Entity<Smoke>, cx: &mut TestAppContext, predicate: impl Fn(&Live) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            predicate(&this.terminal.live)
        }) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "expected core frame was not published: {}",
            view.update(cx, |this, _| this.terminal.live.status.clone())
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn text(live: &Live) -> String {
    live.surface
        .as_ref()
        .map(|s| s.frame.cells.iter().map(|c| c.symbol.as_str()).collect())
        .unwrap_or_default()
}
fn start(view: &Entity<Smoke>, cx: &mut TestAppContext) -> mpsc::Receiver<(u32, Vec<u8>)> {
    let (backend, wire) = crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait_frame(view, cx, |live| live.connected);
    wire
}
fn command(view: &Entity<Smoke>, cx: &mut TestAppContext, command: Command) {
    view.update(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core session"))
            .send(command)
            .unwrap_or_else(|e| panic!("command: {e}"));
    });
}

fn receive(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    wire: &mpsc::Receiver<(u32, Vec<u8>)>,
) -> (u32, Vec<u8>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        // UIKit paints can request another resize. Pump the normal UI poll so
        // its matching frame releases queued input, as the running app does.
        view.update(cx, |this, cx| this.poll_terminal(cx));
        if let Ok(receipt) = wire.recv_timeout(Duration::from_millis(5)) {
            return receipt;
        }
        assert!(
            Instant::now() < deadline,
            "wire timeout: {:?}",
            view.update(cx, |this, _| (
                this.terminal.input.ready,
                this.terminal.size,
                this.terminal.live.status.clone()
            ))
        );
    }
}

#[gpui::test]
fn hidden_palette_shortcut_keeps_core_text_and_paste_live(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let wire = start(&view, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("PASTE".into()));
    // start_paste refuses while a frame is pending, which on a loaded host can
    // still be the case right after connect. Wait for input to be ready first.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            this.terminal.input.ready
        })
    }) {
        assert!(
            Instant::now() < deadline,
            "terminal input never became ready"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.refresh_terminal_input();
            let keystroke = Keystroke::parse("cmd-shift-p").unwrap_or_else(|e| panic!("key: {e}"));
            this.terminal_key_down(
                &KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            this.terminal_key_up(&KeyUpEvent { keystroke }, window, cx);
            assert!(
                !this.actions.palette.is_open(),
                "core shortcut opened an invisible palette"
            );
            this.replace_text_in_range(None, "TEXT", window, cx);
            this.start_paste(false, cx);
            this.replace_text_in_range(None, "END", window, cx);
        })
    });
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"END") {
        let (channel, part) = receive(&view, cx, &wire);
        assert_eq!(channel, 1);
        bytes.extend(part);
    }
    assert_eq!(bytes, b"TEXTPASTEEND");
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

#[gpui::test]
fn pending_herdr1_navigation_is_discarded_before_first_core_frame(cx: &mut TestAppContext) {
    // This fixture drives resize explicitly. A rendered root would enqueue
    // its own viewport size, which the worker can publish in the same batch.
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    let (client, old_wire, release) =
        crate::mock_peer::connect_controlled().unwrap_or_else(|e| panic!("old peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("private-core");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    wait_frame(&view, cx, |live| live.surface.is_some());
    view.update(cx, |this, _| {
        this.run_action(sheprd_commands::Command::Tab)
            .unwrap_or_else(|e| panic!("navigate: {e}"));
    });
    loop {
        let request = old_wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("old request: {e}"));
        if matches!(
            request,
            sheprd_client::protocol::ClientMessage::ClientShellEndpointRequest { .. }
        ) {
            break;
        }
    }
    let (backend, wire) = crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let inbox = view.update(cx, |this, cx| {
        assert!(this.terminal.navigating.is_some());
        // Same host: select_host deliberately retains the old TerminalView.
        this.connect_core_using(cx, move |_| Ok(backend));
        this.terminal.link.inbox.clone()
    });
    // Force the race: publish the first connected core frame before any UI poll.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !inbox.lock().unwrap_or_else(|e| e.into_inner()).connected {
        assert!(Instant::now() < deadline, "core frame timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    wait_frame(&view, cx, |live| live.connected);
    view.update(cx, |this, _| {
        assert!(
            this.terminal.navigating.is_none(),
            "Herdr 1 navigation survived core open"
        );
        this.terminal
            .resize_if_ready(sheprd_client::ConnectOptions {
                surface_size: sheprd_client::protocol::ClientSurfaceSize {
                    cols: 100,
                    rows: 30,
                },
                ..Default::default()
            });
    });
    wait_frame(&view, cx, |live| {
        live.surface
            .as_ref()
            .is_some_and(|s| s.frame.width == 100 && s.frame.height == 30)
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.replace_text_in_range(None, "CORE", window, cx);
        })
    });
    assert_eq!(receive(&view, cx, &wire), (1, b"CORE".to_vec()));
    drop(release);
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

#[gpui::test]
fn pane_exit_in_a_split_closes_it_and_keeps_other_pane_live(cx: &mut TestAppContext) {
    // This fixture drives resize explicitly. A rendered root would enqueue
    // its own viewport size, which the worker can publish in the same batch.
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    let wire = start(&view, cx);
    command(&view, cx, Command::Split);
    wait_frame(&view, cx, |live| {
        live.status.contains("2 pane(s)") && text(live).contains("pane 2")
    });
    let second = view.update(cx, |this, _| {
        this.terminal
            .live
            .surface
            .as_ref()
            .and_then(|s| s.panes.get(1))
            .map(|p| p.pane_id.clone())
    });
    command(&view, cx, Command::Focus(0));
    wait_frame(&view, cx, |live| live.status.contains("active 1"));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.replace_text_in_range(None, "exit\r", window, cx);
        })
    });
    assert_eq!(receive(&view, cx, &wire), (1, b"exit\r".to_vec()));
    // The ended pane closes, as the desktop client closes one in a split;
    // the session and the other pane stay (owner report 2026-11-24).
    wait_frame(&view, cx, |live| {
        live.status.contains("1 pane(s)")
            && !live.status.contains("ended")
            && live.surface.as_ref().is_some_and(|s| s.panes.len() == 1)
    });
    view.update(cx, |this, _| {
        assert!(
            this.terminal.live.connected,
            "live pane disconnected on sibling exit"
        );
        let pane = this
            .terminal
            .live
            .surface
            .as_ref()
            .and_then(|s| s.panes.first())
            .map(|p| p.pane_id.clone());
        assert!(second.is_some());
        assert_eq!(pane, second, "the surviving pane is pane 2");
    });
    // Resize reaches the surviving pane, now the whole column.
    view.update(cx, |this, _| {
        this.terminal
            .resize_if_ready(sheprd_client::ConnectOptions {
                surface_size: sheprd_client::protocol::ClientSurfaceSize {
                    cols: 100,
                    rows: 30,
                },
                ..Default::default()
            });
    });
    wait_frame(&view, cx, |live| {
        live.status.contains("active 1")
            && live.surface.as_ref().is_some_and(|s| s.frame.width == 100)
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.replace_text_in_range(None, "SURVIVOR", window, cx);
        })
    });
    assert_eq!(receive(&view, cx, &wire), (2, b"SURVIVOR".to_vec()));
    wait_frame(&view, cx, |live| {
        live.connected && text(live).contains("SURVIVOR")
    });
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

#[gpui::test]
fn last_pane_exit_keeps_the_session_connected(cx: &mut TestAppContext) {
    // The tab's only pane ends: it keeps its final screen and refuses input,
    // but the session is still connected (other tabs, New Tab, Close Tab).
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    let wire = start(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.replace_text_in_range(None, "exit\r", window, cx);
        })
    });
    assert_eq!(receive(&view, cx, &wire), (1, b"exit\r".to_vec()));
    wait_frame(&view, cx, |live| {
        live.status.contains("ended: 1") && text(live).contains("pane exited")
    });
    view.update(cx, |this, _| {
        assert!(
            this.terminal.live.connected,
            "the session disconnected when its last pane ended"
        );
        assert!(
            crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
                .is_none(),
            "ended pane accepts input"
        );
        this.terminal.core.take();
    });
}

#[gpui::test]
fn herdr1_mismatch_before_core_does_not_block_background_return(cx: &mut TestAppContext) {
    core_return_after_old_mismatch(cx, false);
}
#[gpui::test]
fn herdr1_mismatch_after_core_does_not_block_background_return(cx: &mut TestAppContext) {
    core_return_after_old_mismatch(cx, true);
}
fn core_return_after_old_mismatch(cx: &mut TestAppContext, late: bool) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let old_inbox = view.update(cx, |this, _| {
        this.select_host("private-core");
        this.terminal.link.inbox.clone()
    });
    let mismatch = || {
        old_inbox.lock().unwrap_or_else(|e| e.into_inner()).apply(
            sheprd_client::ClientEvent::VersionMismatch(
                sheprd_client::VersionMismatch::DaemonOutdated {
                    server_version: Some("old-herdr-1".into()),
                },
            ),
        );
    };
    if !late {
        mismatch();
    }
    let (backend, _) = crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (release, wait) = mpsc::channel();
    view.update(cx, |this, cx| {
        this.connect_core_using(cx, move |_| {
            wait.recv().map_err(|e| crate::Error::Ssh(e.to_string()))?;
            Ok(backend)
        });
    });
    if late {
        mismatch();
    }
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    wait_frame(&view, cx, |live| live.connected && live.surface.is_some());
    // The retired reader really did retain its mismatch; only the new core
    // state must be isolated. No reader is allowed to clear another's state.
    assert!(
        old_inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .version_mismatch
            .get()
            .is_some()
    );
    let (backend, wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("return peer: {e}"));
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(backend);
        this.lifecycle(gpui::AppLifecyclePhase::Background, cx);
        let paused = this.terminal.link.generation;
        this.lifecycle(gpui::AppLifecyclePhase::Active, cx);
        assert!(
            this.terminal.link.generation > paused,
            "old Herdr 1 mismatch blocked core lifecycle reconnect; late={late}"
        );
        assert!(
            this.terminal.core_test_backend.is_none(),
            "automatic core connector was not reached"
        );
        assert!(this.terminal.link.stop_reason.get().is_none());
    });
    wait_frame(&view, cx, |live| {
        live.connected && live.version_mismatch.get().is_none()
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.replace_text_in_range(None, "RETURNED", window, cx);
        })
    });
    assert_eq!(receive(&view, cx, &wire), (1, b"RETURNED".to_vec()));
    wait_frame(&view, cx, |live| text(live).contains("RETURNED"));
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

#[gpui::test]
fn sh1_155_inactive_keeps_core_identity_input_and_paint(cx: &mut TestAppContext) {
    for automatic in [true, false] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let wire = start(&view, cx);
        view.update(cx, |this, cx| {
            this.terminal.reconnect.automatic = automatic;
            let generation = this.terminal.link.generation;
            let inbox = this.terminal.link.inbox.clone();
            let finished = this
                .terminal
                .core
                .as_ref()
                .unwrap_or_else(|| panic!("core"))
                .finished
                .clone();
            for phase in [
                gpui::AppLifecyclePhase::Inactive,
                gpui::AppLifecyclePhase::Active,
            ] {
                this.lifecycle(phase, cx);
                assert!(!this.terminal.reconnect.suspended);
                let core = this
                    .terminal
                    .core
                    .as_ref()
                    .unwrap_or_else(|| panic!("core closed while inactive"));
                assert!(Arc::ptr_eq(&finished, &core.finished));
                assert!(Arc::ptr_eq(&inbox, &this.terminal.link.inbox));
                assert_eq!(generation, this.terminal.link.generation);
                assert!(this.terminal.live.connected);
            }
        });
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.refresh_terminal_input();
                this.terminal.input.fresh_gesture();
                this.replace_text_in_range(None, "INACTIVE", window, cx);
            })
        });
        assert_eq!(receive(&view, cx, &wire), (1, b"INACTIVE".to_vec()));
        wait_frame(&view, cx, |live| text(live).contains("INACTIVE"));
        view.update(cx, |this, cx| {
            this.lifecycle(gpui::AppLifecyclePhase::Background, cx);
            assert!(this.terminal.core.is_none());
            assert!(!this.terminal.live.connected);
            assert!(this.terminal.reconnect.suspended);
        });
    }
}

/// Each switch attaches the tab's terminals again: the channels of the tab
/// left behind must close, or every switch leaves one open for good.
#[gpui::test]
fn issue_751_switching_tabs_all_day_leaves_one_open_channel(cx: &mut TestAppContext) {
    use super::live_core_tests::{tabs, wait_tab};
    use std::sync::atomic::Ordering;
    const ROUND_TRIPS: usize = 200;
    let probe = crate::core_mock::paste::Probe::default();
    let (backend, _wire) = crate::core_mock::Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait_frame(&view, cx, |live| live.connected);
    let first = tabs(&view, cx)[0].id.clone();
    command(&view, cx, Command::NewTab);
    let deadline = Instant::now() + Duration::from_secs(10);
    while tabs(&view, cx).len() != 2 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        assert!(Instant::now() < deadline, "second tab not listed");
        std::thread::sleep(Duration::from_millis(5));
    }
    let second = tabs(&view, cx)[1].id.clone();
    assert_ne!(first, second);
    let before = probe.attached.load(Ordering::Acquire);
    for _ in 0..ROUND_TRIPS {
        for id in [&first, &second] {
            command(&view, cx, Command::SelectTab(id.clone()));
            wait_tab(&view, cx, id);
        }
    }
    let attached = probe.attached.load(Ordering::Acquire);
    assert_eq!(attached - before, 2 * ROUND_TRIPS, "one attach per switch");
    let deadline = Instant::now() + Duration::from_secs(10);
    let open = || attached - probe.detached.load(Ordering::Acquire);
    while open() != 1 {
        assert!(Instant::now() < deadline, "{} channels still open", open());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(tabs(&view, cx).len(), 2);
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

/// Review 8276471800: `exit` in the last pane leaves its final screen, and
/// the hosts and a new tab stay one tap away without a reconnect.
#[gpui::test]
fn review_8276471800_after_exit_the_hosts_and_a_new_tab_still_open(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let wire = start(&view, cx);
    let type_text = |cx: &mut gpui::VisualTestContext, text: &str| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.refresh_terminal_input();
                this.terminal.input.fresh_gesture();
                this.replace_text_in_range(None, text, window, cx);
            });
        });
    };
    type_text(cx, "exit\r");
    assert_eq!(receive(&view, cx, &wire), (1, b"exit\r".to_vec()));
    wait_frame(&view, cx, |live| {
        live.status.contains("ended: 1") && text(live).contains("pane exited")
    });
    let generation = view.read_with(cx, |this, _| this.terminal.link.generation);

    view.update(cx, |this, cx| assert!(this.open_hosts(cx)));
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        assert!(this.shell.hosts_sheet.list_open, "the hosts are reachable");
        this.hosts_close(cx);
    });
    cx.run_until_parked();

    // As the New Tab button: refused if the ended pane made the catalog so.
    view.update(cx, |this, _| {
        this.run_action(sheprd_commands::Command::Tab)
            .unwrap_or_else(|error| panic!("New Tab: {error}"));
    });
    wait_frame(&view, cx, |live| {
        live.connected && !live.status.contains("ended") && live.surface.is_some()
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
            .is_none()
    }) {
        assert!(Instant::now() < deadline, "the new pane takes no input");
        std::thread::sleep(Duration::from_millis(5));
    }
    type_text(cx, "AFTER");
    let (channel, bytes) = receive(&view, cx, &wire);
    assert_eq!(bytes, b"AFTER");
    assert_ne!(channel, 1, "typed into the new terminal");
    view.update(cx, |this, _| {
        assert_eq!(this.terminal.link.generation, generation, "no reconnect");
        assert!(this.terminal.live.connected);
        this.terminal.core.take();
    });
}

/// Issue 2141: a window squeezed to one column while a program writes wide
/// characters. The emulator cannot hold them in one column, and its panic
/// ended the connection.
#[gpui::test]
fn issue_2141_a_squeezed_window_keeps_the_terminal_running(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    let wire = start(&view, cx);
    let one = Size::new(1, 24).unwrap_or_else(|e| panic!("size: {e}"));
    let whole = Size::new(80, 24).unwrap_or_else(|e| panic!("size: {e}"));
    command(&view, cx, Command::Resize(one));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.replace_text_in_range(None, "界界", window, cx);
        });
    });
    assert_eq!(receive(&view, cx, &wire).1, "界界".as_bytes());
    command(&view, cx, Command::Resize(whole));
    wait_frame(&view, cx, |live| {
        live.connected
            && text(live).contains('界')
            && live.surface.as_ref().is_some_and(|s| s.frame.width == 80)
    });
    view.update(cx, |this, _| this.terminal.core.take());
}
