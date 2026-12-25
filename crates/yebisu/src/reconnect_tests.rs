use super::*;
use crate::{mock_peer, terminal_input::TerminalInput};
use gpui::{AppContext, TestAppContext};
use sheprd_client::ClientEvent;
use std::sync::Arc;

fn live() -> Live {
    let mut live = Live::default();
    live.connected = true;
    live.apply(ClientEvent::Snapshot(Arc::new(
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture {e}")),
    )));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(7))));
    live
}
#[test]
fn per_host_generation_does_not_reuse_previous_attempt() {
    let mut state = Reconnect::default();
    assert_eq!(state.begin("a@host".into()), 1);
    assert_eq!(state.begin("b@host".into()), 1);
    assert!(!state.current("a@host", 1));
    assert_eq!(state.begin("a@host".into()), 2);
    assert!(!state.current("a@host", 1));
    assert!(!state.current("b@host", 1));
    assert!(state.current("a@host", 2));
}
#[test]
fn reconnect_discards_held_input_marked_text_and_disconnected_typing() {
    let mut input = TerminalInput::default();
    input.sync(&live(), 1, None);
    input.ready = false;
    let event = input
        .commit("queued")
        .unwrap_or_else(|| panic!("ready target"));
    input.queue(event);
    input.mark("旧かな", Some(0..1));
    input.sync(&Live::default(), 2, None);
    assert!(input.composition.text.is_empty());
    assert!(input.commit("typed while disconnected").is_none());
    input.mark("disconnected composition", None);
    input.sync(&live(), 3, None);
    assert!(input.next().is_none());
    assert!(input.composition.text.is_empty());
    assert!(input.commit("late old commit").is_none());
    input.fresh_gesture();
    assert!(input.commit("fresh input").is_some());
}
#[gpui::test]
fn lifecycle_isolates_old_inbox_and_does_not_redial_in_manual_mode(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.terminal.open = true;
        this.terminal.reconnect.begin("a@host".into());
        this.terminal.reconnect.automatic = false;
        this.terminal.live = live();
        this.terminal.input.sync(&this.terminal.live, 0, None);
        this.terminal.input.mark("古い変換", None);
        let old = this.terminal.link.inbox.clone();
        this.lifecycle(AppLifecyclePhase::Background, cx);
        let generation = this.terminal.link.generation;
        this.lifecycle(AppLifecyclePhase::Background, cx);
        assert_eq!(this.terminal.link.generation, generation);
        old.lock()
            .unwrap_or_else(|e| panic!("lock {e}"))
            .apply(ClientEvent::Surface(Arc::new(mock_peer::surface(7))));
        this.lifecycle(AppLifecyclePhase::Active, cx);
        this.poll_terminal(cx);
        assert_eq!(this.terminal.link.generation, generation);
        assert!(this.terminal.live.surface.is_none());
        assert!(this.terminal.input.composition.text.is_empty());
        assert!(this.terminal.input.commit("late").is_none());
    });
}
#[gpui::test]
fn version_mismatch_never_automatically_reconnects(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.terminal.open = true;
        this.terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("lock {e}"))
            .apply(ClientEvent::VersionMismatch(
                sheprd_client::VersionMismatch::DaemonOutdated {
                    server_version: Some("0.8".into()),
                },
            ));
        assert!(this.terminal.live.version_mismatch.get().is_none());
        this.lifecycle(AppLifecyclePhase::Background, cx);
        let generation = this.terminal.link.generation;
        this.lifecycle(AppLifecyclePhase::Active, cx);
        assert_eq!(this.terminal.link.generation, generation);
        assert!(this.terminal.live.status.contains("Version mismatch:"));
        assert!(this.terminal.live.status.contains("0.8"));
        this.connect_terminal(cx);
        assert_eq!(this.terminal.link.generation, generation);
    });
}

#[gpui::test]
fn late_reader_mismatch_survives_pause_and_stale_completion(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.terminal.open = true;
        this.terminal.reconnect.begin("a@host".into());
        let old = this.terminal.link.inbox.clone();
        let old_generation = this.terminal.link.generation;
        this.lifecycle(AppLifecyclePhase::Background, cx);
        old.lock()
            .unwrap_or_else(|e| panic!("lock {e}"))
            .apply(ClientEvent::VersionMismatch(
                sheprd_client::VersionMismatch::DaemonOutdated {
                    server_version: Some("late-0.8".into()),
                },
            ));
        let generation = this.terminal.link.generation;
        this.terminal.link.install(
            old_generation,
            Err(crate::Error::Ssh("late completion".into())),
        );
        this.lifecycle(AppLifecyclePhase::Active, cx);
        this.poll_terminal(cx);
        assert_eq!(this.terminal.link.generation, generation);
        assert!(this.terminal.live.status.contains("late-0.8"));
        assert!(!this.terminal.live.connected);
        assert!(this.terminal.live.surface.is_none());
    });
}

#[gpui::test]
fn hidden_host_mismatch_is_retained_without_polling(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.terminal.reconnect.begin("selected@host".into());
        let hidden = this.board.hidden.entry("hidden@host".into()).or_default();
        hidden.reconnect.begin("hidden@host".into());
        hidden
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("lock {e}"))
            .apply(ClientEvent::VersionMismatch(
                sheprd_client::VersionMismatch::DaemonOutdated {
                    server_version: Some("hidden-0.8".into()),
                },
            ));
        this.lifecycle(AppLifecyclePhase::Background, cx);
        let generation = this.board.hidden["hidden@host"].link.generation;
        this.lifecycle(AppLifecyclePhase::Active, cx);
        let hidden = &this.board.hidden["hidden@host"];
        assert_eq!(hidden.link.generation, generation);
        assert!(hidden.live.status.contains("hidden-0.8"));
    });
}

#[gpui::test]
fn busy_inbox_does_not_block_pause_and_late_reason_reaches_ui(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.terminal.open = true;
        this.terminal.reconnect.automatic = false;
        let old = this.terminal.link.inbox.clone();
        let mut reader = old.lock().unwrap_or_else(|e| panic!("lock {e}"));
        this.lifecycle(AppLifecyclePhase::Background, cx);
        this.lifecycle(AppLifecyclePhase::Active, cx);
        this.poll_terminal(cx);
        reader.apply(ClientEvent::VersionMismatch(
            sheprd_client::VersionMismatch::DaemonOutdated {
                server_version: Some("late-busy-0.8".into()),
            },
        ));
        drop(reader);
        this.poll_terminal(cx);
        assert!(this.terminal.live.status.contains("late-busy-0.8"));
        let generation = this.terminal.link.generation;
        this.connect_terminal(cx);
        assert_eq!(this.terminal.link.generation, generation);
    });
}

#[gpui::test]
fn first_foreground_begins_each_new_hidden_host_once(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.select_host("selected@invalid.test");
        this.setup.hosts = vec![
            "selected@invalid.test".into(),
            "hidden-a@invalid.test".into(),
            "hidden-b@invalid.test".into(),
        ];
        assert!(this.board.hidden.is_empty());
        this.lifecycle(AppLifecyclePhase::Background, cx);
        this.lifecycle(AppLifecyclePhase::Active, cx);
        for host in &this.setup.hosts {
            let terminal = if *host == this.terminal.reconnect.target {
                &this.terminal
            } else {
                &this.board.hidden[host]
            };
            assert!(terminal.reconnect.current(host, 1), "one begin for {host}");
        }
        this.lifecycle(AppLifecyclePhase::Active, cx);
        for terminal in this.board.hidden.values() {
            assert!(terminal.reconnect.current(&terminal.reconnect.target, 1));
        }
    });
}

/// The connected view of `host`, selected or hidden.
fn shown<'a>(app: &'a Smoke, host: &str) -> &'a crate::terminal_view::TerminalView {
    app.terminal_for(host, crate::shell::HerdrKind::Herdr1)
        .unwrap_or_else(|| panic!("no view of {host}"))
}

/// herdr-app#1051: the screen sleeps and wakes, and what the closed
/// connections still had to say arrives late. Nothing dies, nothing of it is
/// shown, and typing goes to the new connection only.
#[gpui::test]
fn issue_1051_late_events_after_each_unlock_reach_nothing(cx: &mut TestAppContext) {
    const SELECTED: &str = "selected@invalid.test";
    const HIDDEN: &str = "hidden@invalid.test";
    const LATE: u64 = 7777;
    let peer = || mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (first, second) = (peer(), peer());
    let mut wires = vec![first.1];
    view.update(cx, |this, _| {
        this.on_mac = false;
        this.setup.hosts = vec![SELECTED.into(), HIDDEN.into()];
        for (host, client) in [(HIDDEN, second.0), (SELECTED, first.0)] {
            this.select_host(host);
            this.terminal.open = true;
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
        }
    });
    let connected = |cx: &mut gpui::VisualTestContext, round: usize| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            [SELECTED, HIDDEN].iter().all(|host| {
                let live = &shown(this, host).live;
                live.connected && live.surface.is_some()
            })
        }) {
            assert!(
                std::time::Instant::now() < deadline,
                "round {round}: not back"
            );
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    connected(cx, 0);
    for round in 1..=20 {
        let (selected, hidden) = (peer(), peer());
        wires.push(selected.1);
        view.update(cx, |this, cx| {
            let old = [SELECTED, HIDDEN].map(|host| {
                let link = &shown(this, host).link;
                (host, link.inbox.clone(), link.generation)
            });
            this.lifecycle(AppLifecyclePhase::Inactive, cx);
            this.lifecycle(AppLifecyclePhase::Background, cx);
            let late = || {
                let mut surface = mock_peer::surface(7);
                surface.surface_revision = LATE;
                ClientEvent::Surface(Arc::new(surface))
            };
            for (host, inbox, generation) in &old {
                let paused = shown(this, host).link.generation;
                assert!(paused > *generation, "round {round}: {host} kept its link");
                inbox
                    .lock()
                    .unwrap_or_else(|e| panic!("lock {e}"))
                    .apply(late());
            }
            // A dial that was under way answers after the screen went dark.
            this.terminal
                .link
                .install(old[0].2, Err(crate::Error::Ssh("late completion".into())));
            this.terminal.link.install(old[0].2, Ok(peer().0));
            assert!(this.terminal.link.handle.is_none(), "an old dial came up");
            this.poll_terminal(cx);
            assert!(!this.terminal.live.status.contains("late completion"));
            this.terminal.test_client = Some(selected.0);
            if let Some(view) = this.board.hidden.get_mut(HIDDEN) {
                view.test_client = Some(hidden.0);
            }
            this.lifecycle(AppLifecyclePhase::Active, cx);
            // And once more after the return.
            for (_, inbox, _) in &old {
                inbox
                    .lock()
                    .unwrap_or_else(|e| panic!("lock {e}"))
                    .apply(late());
            }
        });
        connected(cx, round);
        view.read_with(cx, |this, _| {
            for host in [SELECTED, HIDDEN] {
                let live = &shown(this, host).live;
                let revision = live.surface.as_ref().map(|s| s.surface_revision);
                assert_ne!(revision, Some(LATE), "round {round}: {host} drew the old");
                assert!(!live.status.contains("late completion"));
            }
        });
    }
    for wire in &wires {
        while wire.try_recv().is_ok() {}
    }
    view.update_in(cx, |this, window, cx| {
        this.terminal.size = None;
        this.refresh_terminal_input();
        gpui::EntityInputHandler::replace_text_in_range(this, None, "awake", window, cx);
    });
    let typed = |wire: &std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage>| {
        wire.try_iter().any(|message| {
            matches!(
                message,
                sheprd_client::protocol::ClientMessage::ClientShellPaneInput { .. }
            )
        })
    };
    let last = wires.pop().unwrap_or_else(|| panic!("no peer"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !typed(&last) {
        assert!(
            std::time::Instant::now() < deadline,
            "the typing never arrived"
        );
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!wires.iter().any(typed), "an old connection got the typing");
}
