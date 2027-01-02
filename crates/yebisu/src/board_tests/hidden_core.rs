use crate::{
    app::Smoke,
    core::Command,
    settings::SettingsHost,
    shell::{
        HerdrKind,
        herdr2_frame::sidebar::{CoreRow, herdr2_hosts},
        sidebar::model::HostLink,
    },
};
use gpui::{AppContext, AppLifecyclePhase, Entity, TestAppContext};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

const HOST: &str = "paired";
const SESSION: &str = "review-session";

fn wait_for(
    cx: &mut TestAppContext,
    message: &str,
    mut ready: impl FnMut(&mut TestAppContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready(cx) {
        assert!(Instant::now() < deadline, "{message}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn keep_core(cx: &mut TestAppContext, peer: &crate::core_mock::Host) -> Entity<Smoke> {
    let view = cx.new(Smoke::new);
    let (backend, _wire) = peer
        .recorded(false)
        .unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, cx| {
        app.terminal.core_test_backend = Some(backend);
        app.connect_named_core(HOST.into(), SESSION.into(), None, cx)
            .unwrap_or_else(|error| panic!("{error}"));
    });
    wait_for(cx, "initial core never connected", |cx| {
        view.update(cx, |app, cx| {
            app.poll_terminal(cx);
            app.terminal.live.connected
        })
    });
    view.update(cx, |app, _| app.select_host_kind(HOST, HerdrKind::Herdr1));
    view
}

fn background_and_resume(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    peer: &crate::core_mock::Host,
    reconnect_shell: bool,
) {
    let (backend, _wire) = peer
        .recorded(false)
        .unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, cx| {
        app.terminal.reconnect.automatic = reconnect_shell;
        if reconnect_shell {
            app.terminal.test_client =
                Some(crate::mock_peer::connect_board().unwrap_or_else(|error| panic!("{error}")));
        }
        app.lifecycle(AppLifecyclePhase::Background, cx);
        let hidden = app
            .board
            .hidden_core
            .get_mut(HOST)
            .unwrap_or_else(|| panic!("kept core"));
        assert!(hidden.core.is_none());
        assert!(!hidden.live.connected);
        assert!(hidden.reconnect.suspended);
        hidden.core_test_backend = Some(backend);
        app.lifecycle(AppLifecyclePhase::Foreground, cx);
        app.lifecycle(AppLifecyclePhase::Active, cx);
    });
}

#[gpui::test]
fn background_round_trip_restores_paired_core_rows_without_changing_selection(
    cx: &mut TestAppContext,
) {
    let peer = crate::core_mock::Host::default();
    let view = keep_core(cx, &peer);
    let (old_generation, selection) = view.update(cx, |app, _| {
        (
            app.board.hidden_core[HOST].link.generation,
            app.board.selection,
        )
    });
    background_and_resume(&view, cx, &peer, true);
    wait_for(
        cx,
        "kept core's connected session row did not return",
        |cx| {
            view.update(cx, |app, cx| {
                app.poll_terminal(cx);
                assert_eq!(app.board.selection, selection);
                assert_eq!(app.terminal.reconnect.target, HOST);
                assert_eq!(app.terminal.herdr_kind(), HerdrKind::Herdr1);
                let hosts = herdr2_hosts(&app.shell.sidebar, &app.terminal, &app.board.hidden_core);
                app.terminal.live.connected
                    && hosts.iter().any(|host| {
                        host.host == HOST
                            && host.link == HostLink::Connected
                            && host.generation != old_generation
                            && host.spaces.iter().any(|space| space.id == SESSION)
                    })
            })
        },
    );
    view.update(cx, |app, cx| {
        let hidden = &app.board.hidden_core[HOST];
        let boot = crate::board::snapshot(&hidden.live)
            .unwrap_or_else(|| panic!("core snapshot"))
            .boot_id
            .clone();
        let generation = hidden.link.generation;
        app.lifecycle(AppLifecyclePhase::Active, cx);
        assert_eq!(app.board.hidden_core[HOST].link.generation, generation);
        app.open_herdr2_row(HOST, &boot, generation, CoreRow::Space(SESSION.into()), cx)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(app.terminal.herdr_kind(), HerdrKind::Herdr2);
        assert_eq!(app.terminal.link.generation, generation);
    });
}

#[gpui::test]
fn poll_hidden_updates_a_kept_core_after_return(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let view = keep_core(cx, &peer);
    background_and_resume(&view, cx, &peer, false);
    wait_for(
        cx,
        "poll_hidden did not publish the resumed core frame",
        |cx| {
            view.update(cx, |app, cx| {
                app.poll_hidden(cx);
                app.board.hidden_core[HOST].live.connected
            })
        },
    );
    let revision = view.update(cx, |app, _| {
        let kept = &app.board.hidden_core[HOST];
        let core = kept.core.as_ref().unwrap_or_else(|| panic!("resumed core"));
        let revision = crate::board::snapshot(&kept.live)
            .unwrap_or_else(|| panic!("resumed snapshot"))
            .revision;
        core.send(Command::NewTab)
            .unwrap_or_else(|error| panic!("{error}"));
        revision
    });
    wait_for(cx, "poll_hidden did not publish the new core tab", |cx| {
        view.update(cx, |app, cx| {
            app.poll_hidden(cx);
            assert_eq!(app.terminal.herdr_kind(), HerdrKind::Herdr1);
            assert!(crate::board::snapshot(&app.terminal.live).is_none());
            let kept = &app.board.hidden_core[HOST];
            crate::board::snapshot(&kept.live).is_some_and(|snapshot| snapshot.revision > revision)
                && kept.core.as_ref().is_some_and(|core| {
                    core.sessions(kept.live.input_epoch)
                        .iter()
                        .any(|session| session.name == SESSION && session.tabs.len() == 2)
                })
        })
    });
}

#[gpui::test]
fn leaving_destination_keeps_resumed_core_and_link(cx: &mut TestAppContext) {
    let peer = crate::core_mock::Host::default();
    let view = keep_core(cx, &peer);
    background_and_resume(&view, cx, &peer, false);
    wait_for(cx, "resumed core never connected", |cx| {
        view.update(cx, |app, cx| {
            app.poll_hidden(cx);
            app.board.hidden_core[HOST].live.connected
        })
    });
    let (finished, generation) = view.update(cx, |app, _| {
        let kept = &app.board.hidden_core[HOST];
        let worker = kept
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("no resumed worker"));
        let finished = worker.finished.clone();
        let epoch = worker.probe_input_epoch();
        let inbox = kept.link.inbox.clone();
        let active = kept.link.notification_active.clone();
        let generation = kept.link.generation;
        app.select_host_kind("elsewhere", HerdrKind::Herdr1);
        let kept = &app.board.hidden_core[HOST];
        let worker = kept
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("leaving the destination retired its worker"));
        assert!(Arc::ptr_eq(&finished, &worker.finished));
        assert!(
            worker.probe_input_epoch() > epoch,
            "leaving did not cancel the queued input"
        );
        assert!(kept.live.connected);
        assert!(Arc::ptr_eq(&inbox, &kept.link.inbox));
        assert!(active.load(Ordering::Acquire));
        assert_eq!(kept.link.generation, generation);
        (finished, generation)
    });
    // The worker keeps running while another host is shown.
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!finished.load(Ordering::Acquire));
    view.update(cx, |app, cx| {
        app.poll_hidden(cx);
        let hosts = herdr2_hosts(&app.shell.sidebar, &app.terminal, &app.board.hidden_core);
        assert!(hosts.iter().any(|host| {
            host.host == HOST
                && host.link == HostLink::Connected
                && host.spaces.iter().any(|space| space.id == SESSION)
        }));
        // Coming back takes the kept connection, with no dial.
        app.select_host_kind(HOST, HerdrKind::Herdr2);
        assert_eq!(app.terminal.herdr_kind(), HerdrKind::Herdr2);
        assert_eq!(app.terminal.link.generation, generation);
        assert!(app.terminal.live.connected);
        assert!(
            app.terminal
                .core
                .as_ref()
                .is_some_and(|core| Arc::ptr_eq(&core.finished, &finished))
        );
    });
}

#[gpui::test]
fn connected_hidden_core_keeps_the_display_awake(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |app, cx| {
        app.select_host_kind(HOST, HerdrKind::Herdr2);
        app.terminal.live.connected = true;
        app.select_host_kind(HOST, HerdrKind::Herdr1);
        assert!(!app.terminal.live.connected);
        app.sync_keep_awake(cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.active_idle_sleep_preventions(), 1);
    view.update(cx, |app, cx| {
        app.board
            .hidden_core
            .get_mut(HOST)
            .unwrap_or_else(|| panic!("kept core"))
            .live
            .connected = false;
        app.sync_keep_awake(cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.active_idle_sleep_preventions(), 0);
}

#[gpui::test]
fn hidden_core_receives_saved_input_settings(cx: &mut TestAppContext) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/hidden-core-settings-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    let settings = serde_json::json!({
        "version": 1,
        "language": "en-US",
        "compact": false,
        "terminal_priority": false,
        "board_hidden": false,
        "option_key": "alt",
        "command_key": "ctrl",
        "japanese_candidates": "caret",
        "return_policy": "tap",
    });
    std::fs::write(root.join("yebisu-settings.json"), settings.to_string())
        .unwrap_or_else(|error| panic!("{error}"));
    let view = cx.new(Smoke::new);
    view.update(cx, |app, _| {
        app.select_host_kind(HOST, HerdrKind::Herdr2);
        app.select_host_kind(HOST, HerdrKind::Herdr1);
        app.settings =
            Some(SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}")));
    });
    wait_for(cx, "saved settings were not loaded", |cx| {
        view.update(cx, |app, cx| {
            app.poll_settings(cx);
            app.settings.as_ref().is_some_and(SettingsHost::ready)
        })
    });
    view.update(cx, |app, _| {
        app.sync_input_settings();
        assert!(
            app.terminal.input.options.option_alt,
            "selected view loaded the file"
        );
        let hidden = &app.board.hidden_core[HOST];
        assert!(hidden.input.options.option_alt);
        assert!(hidden.input.options.command_control);
        assert!(hidden.input.options.caret_anchor);
        assert!(!hidden.reconnect.automatic);
    });
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

/// dc-menu-inactive/155-6.11 and 6.12: a Herdr 2 host is connected behind the
/// shown one while the app is only inactive (the app switcher, a notification).
/// Its session goes on: same worker, same channel, and it is drawn again.
#[gpui::test]
fn sh1_155_inactive_keeps_a_hidden_herdr2_session(cx: &mut TestAppContext) {
    for automatic in [true, false] {
        let what = format!("dc-menu-inactive/155-6.11 6.12, Return automatic={automatic}");
        let (away, shown) = (
            crate::core_mock::Host::default(),
            crate::core_mock::Host::default(),
        );
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
        cx.update(|window, _| window.activate_window());
        let (mut wires, mut terminals) = (Vec::new(), Vec::new());
        for (name, peer) in [(HOST, &away), ("front", &shown)] {
            let (backend, wire) = peer.recorded(false).unwrap_or_else(|e| panic!("{e}"));
            view.update(cx, |app, cx| {
                app.terminal.core_test_backend = Some(backend);
                app.connect_named_core(name.into(), SESSION.into(), None, cx)
                    .unwrap_or_else(|e| panic!("{e}"));
                app.terminal.reconnect.automatic = automatic;
            });
            wait_for(cx, "a core never connected", |cx| {
                view.update(cx, |app, cx| {
                    app.poll_terminal(cx);
                    app.refresh_terminal_input();
                    app.terminal.input.ready
                })
            });
            wires.push(wire);
            terminals.push(view.read_with(cx, |app, _| {
                crate::board::snapshot(&app.terminal.live)
                    .and_then(|s| s.focused_pane_id.clone())
                    .unwrap_or_default()
            }));
        }
        let (spare, _spare_wire) = away.recorded(false).unwrap_or_else(|e| panic!("{e}"));
        let (send, records) = std::sync::mpsc::sync_channel(4096);
        let identity = |app: &Smoke| {
            let terminal = app
                .terminal_for(HOST, HerdrKind::Herdr2)
                .unwrap_or_else(|| panic!("the hidden view is gone"));
            let worker = terminal.core.as_ref();
            (
                worker
                    .unwrap_or_else(|| panic!("the hidden session ended"))
                    .finished
                    .clone(),
                terminal.link.inbox.clone(),
                terminal.link.generation,
            )
        };
        let before = view.update(cx, |app, cx| {
            let hidden = app.board.hidden_core.get_mut(HOST);
            hidden
                .unwrap_or_else(|| panic!("no hidden view"))
                .core_test_backend = Some(spare);
            let before = identity(app);
            app.observation = crate::observation::Observation::injected(send);
            app.lifecycle(AppLifecyclePhase::Inactive, cx);
            before
        });
        away.history()
            .deliver_fixture(&terminals[0], b"while-away ");
        view.update(cx, |app, cx| app.lifecycle(AppLifecyclePhase::Active, cx));
        cx.run_until_parked();
        let row = "sidebar-host-paired";
        let at = cx.debug_bounds(row).unwrap_or_else(|| panic!("no {row}"));
        cx.simulate_click(at.center(), gpui::Modifiers::none());
        let drawn = |app: &Smoke, text: &str| {
            let surface = app.terminal.live.surface.as_ref();
            surface.is_some_and(|surface| {
                let cells = surface.frame.cells.iter();
                cells
                    .map(|c| c.symbol.as_str())
                    .collect::<String>()
                    .contains(text)
            })
        };
        wait_for(
            cx,
            "155-6.12: output of the inactive time is not drawn",
            |cx| {
                view.update(cx, |app, cx| {
                    app.poll_terminal(cx);
                    app.refresh_terminal_input();
                    app.terminal.reconnect.target == HOST
                        && app.terminal.input.ready
                        && drawn(app, "while-away")
                })
            },
        );
        cx.run_until_parked();
        view.update_in(cx, |app, window, cx| {
            let now = identity(app);
            assert!(Arc::ptr_eq(&before.0, &now.0), "{what}: another worker");
            assert!(Arc::ptr_eq(&before.1, &now.1), "{what}: another mailbox");
            assert_eq!(before.2, now.2, "{what}: another connection");
            assert!(app.terminal.core_test_backend.is_some(), "{what}: dialed");
            gpui::EntityInputHandler::replace_text_in_range(app, None, "token", window, cx);
        });
        away.history()
            .deliver_fixture(&terminals[0], b" after-return ");
        wait_for(cx, "155-6.12: the session does not paint any more", |cx| {
            view.update(cx, |app, cx| {
                app.poll_terminal(cx);
                drawn(app, "after-return")
            })
        });
        wait_for(cx, "155-6.11: the text did not arrive", |cx| {
            view.update(cx, |app, cx| {
                app.poll_terminal(cx);
                drawn(app, "token")
            })
        });
        // The last of it is in the window too, drawn because the poll asked.
        cx.run_until_parked();
        let newest = view.read_with(cx, |app, _| {
            let surface = app.terminal.live.surface.as_ref();
            surface.map(|surface| surface.surface_revision)
        });
        let painted = records
            .try_iter()
            .filter(|r| r["kind"] == "terminal")
            .last();
        let painted = painted.unwrap_or_else(|| panic!("{what}: no terminal was painted"));
        assert_eq!(
            (painted["host"].as_str(), painted["surface"].as_u64()),
            (Some(HOST), newest),
            "{what}: the painted host and its surface"
        );
        let received = wires.iter().map(|wire| wire.try_iter().collect::<Vec<_>>());
        assert_eq!(
            received.collect::<Vec<_>>(),
            [vec![(1, b"token".to_vec())], vec![]],
            "{what}: once, on the channel of before, and nothing at the other host"
        );
        view.update(cx, |app, _| {
            app.terminal.core.take();
            app.board.hidden_core.clear();
        });
    }
}
