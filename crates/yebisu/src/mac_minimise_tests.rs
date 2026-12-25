//! A minimised window on a Mac sends the phases an iPad sends before it
//! suspends the app, but the app runs on: its connections stay. Real wire
//! peers, through the lifecycle adapter `app.rs` registers.
use super::connection_phase;
use crate::{
    app::Smoke,
    core_mock::{Host, paste::Probe},
    mock_peer,
    shell::HerdrKind,
};
use gpui::{AppLifecyclePhase as Phase, TestAppContext, VisualTestContext, WindowHandle};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const HOST: &str = "mac-paired";
const OTHER: &str = "mac-other";
const MINIMISE: [Phase; 2] = [Phase::Inactive, Phase::Background];
const RESTORE: [Phase; 2] = [Phase::Foreground, Phase::Active];
const SHOWN: [HerdrKind; 2] = [HerdrKind::Herdr1, HerdrKind::Herdr2];

fn client() -> sheprd_client::Client {
    mock_peer::connect().unwrap_or_else(|e| panic!("peer: {e}"))
}

fn update<T>(
    window: WindowHandle<Smoke>,
    cx: &mut TestAppContext,
    change: impl FnOnce(&mut Smoke, &mut gpui::Context<Smoke>) -> T,
) -> T {
    window
        .update(cx, |this, _, cx| change(this, cx))
        .unwrap_or_else(|e| panic!("window: {e}"))
}

#[track_caller]
fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Polls as the app does until `views` views are connected.
#[track_caller]
fn wait_connected(window: WindowHandle<Smoke>, cx: &mut TestAppContext, views: usize) {
    wait("the views connected", || {
        cx.run_until_parked();
        update(window, cx, |this, cx| {
            this.poll_terminal(cx);
            let terminals = this.board.terminals(&this.terminal);
            // A Herdr 2 view dialed off screen has its rows, and no frame yet.
            let connected =
                terminals.filter(|t| t.live.connected && (t.live.surface.is_some() || t.core_mode));
            connected.count() == views
        })
    });
}

fn send(this: &mut Smoke, phases: [Phase; 2], cx: &mut gpui::Context<Smoke>) {
    for phase in phases {
        this.lifecycle(phase, cx);
    }
}

/// A window with three connected views: `HOST`'s Herdr 1 and Herdr 2, of
/// which `shown` is selected, and `OTHER`'s Herdr 1. The probe sees and ends
/// the Herdr 2 link.
fn connected(
    cx: &mut TestAppContext,
    on_mac: bool,
    shown: HerdrKind,
) -> (WindowHandle<Smoke>, Probe) {
    let probe = Probe::default();
    let (backend, _) = Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    let window = cx.add_window(|_, cx| {
        let mut view = Smoke::new(cx);
        view.on_mac = on_mac;
        view
    });
    update(window, cx, |this, cx| {
        this.select_host(HOST);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait_connected(window, cx, 1);
    update(window, cx, |this, cx| {
        this.select_host_kind(HOST, HerdrKind::Herdr1);
        this.terminal.test_client = Some(client());
        this.start_herdr1_connection(HOST.into(), cx);
        let other = this.board.hidden.entry(OTHER.into()).or_default();
        other.test_client = Some(client());
        this.start_herdr1_connection(OTHER.into(), cx);
    });
    wait_connected(window, cx, 3);
    update(window, cx, |this, _| this.select_host_kind(HOST, shown));
    wait_connected(window, cx, 3);
    (window, probe)
}

/// What a new dial or a pause replaces, for each of the three views.
fn links(this: &Smoke) -> Vec<(String, bool, u64, usize)> {
    assert_eq!(this.board.terminals(&this.terminal).count(), 3);
    this.board
        .terminals(&this.terminal)
        .map(|t| {
            (
                t.reconnect.target.clone(),
                t.core_mode,
                t.link.generation,
                Arc::as_ptr(&t.link.inbox) as usize,
            )
        })
        .collect()
}

fn herdr1_readers(this: &Smoke) -> Vec<Arc<AtomicBool>> {
    this.board
        .terminals(&this.terminal)
        .filter(|t| !t.core_mode)
        .map(|t| t.link.drained.clone())
        .collect()
}

/// Ends the links of every host but `keep` from the far side, and gives each
/// ended view a peer for its next dial.
#[track_caller]
fn lose_links(window: WindowHandle<Smoke>, cx: &mut TestAppContext, probe: &Probe, keep: &str) {
    update(window, cx, |this, _| {
        for terminal in this.board.terminals(&this.terminal) {
            if let Some(handle) = &terminal.link.handle
                && terminal.reconnect.target != keep
            {
                handle.disconnect();
            }
        }
    });
    probe.close.store(true, Ordering::Release);
    wait("the links ended", || {
        update(window, cx, |this, cx| {
            this.poll_terminal(cx);
            let mut terminals = this.board.terminals(&this.terminal);
            terminals.all(|t| match &t.core {
                _ if t.reconnect.target == keep => true,
                Some(core) => core.finished() && !t.live.connected,
                None => {
                    t.link.drained.load(Ordering::Acquire)
                        && t.link.reader.as_ref().is_none_or(|r| r.is_finished())
                }
            })
        })
    });
    update(window, cx, |this, _| {
        for terminal in this.board.terminals_mut(&mut this.terminal) {
            if terminal.core_mode {
                let (backend, _) =
                    crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
                terminal.core_test_backend = Some(backend);
            } else if terminal.reconnect.target != keep {
                terminal.test_client = Some(client());
            }
        }
    });
}

#[track_caller]
fn assert_paused(this: &Smoke) {
    for terminal in this.board.terminals(&this.terminal) {
        assert!(terminal.reconnect.suspended);
        assert!(!terminal.live.connected);
        assert!(terminal.link.handle.is_none());
        assert!(terminal.core.is_none());
    }
}

#[test]
fn only_background_on_a_mac_changes_its_meaning() {
    for phase in [
        Phase::Active,
        Phase::Inactive,
        Phase::Background,
        Phase::Foreground,
        Phase::Disconnected,
    ] {
        assert_eq!(connection_phase(phase, false), phase);
        let on_mac = connection_phase(phase, true);
        if phase == Phase::Background {
            assert_eq!(on_mac, Phase::Inactive);
        } else {
            assert_eq!(on_mac, phase);
        }
    }
}

/// The same phases on an iPad, where the system suspends the app after them.
#[gpui::test]
fn background_pauses_every_link_on_an_ipad(cx: &mut TestAppContext) {
    for shown in SHOWN {
        let (window, probe) = connected(cx, false, shown);
        update(window, cx, |this, cx| {
            send(this, MINIMISE, cx);
            assert_paused(this);
        });
        wait("the Herdr 2 link stayed open", || {
            probe.eof.load(Ordering::Acquire)
        });
    }
}

#[gpui::test]
fn a_minimised_mac_window_keeps_every_link_and_the_typed_text(cx: &mut TestAppContext) {
    for shown in SHOWN {
        let (window, probe) = connected(cx, true, shown);
        let before = update(window, cx, |this, cx| {
            this.redial.enabled = true;
            this.terminal.needs_focus = false;
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.terminal.input.mark("かな", None);
            assert_eq!(this.terminal.input.composition.text, "かな");
            let before = links(this);
            send(this, MINIMISE, cx);
            before
        });
        // The app's polls go on while the window is minimised.
        wait_connected(window, cx, 3);
        update(window, cx, |this, cx| {
            assert_eq!(links(this), before, "minimised");
            send(this, RESTORE, cx);
            assert_eq!(links(this), before, "back");
            assert!(!this.terminal.needs_focus, "the return took the focus");
            assert_eq!(this.terminal.input.composition.text, "かな");
            for terminal in this.board.terminals(&this.terminal) {
                assert!(!terminal.reconnect.suspended);
                assert!(terminal.live.connected);
                assert!(!terminal.link.drained.load(Ordering::Acquire) || terminal.core_mode);
            }
        });
        assert!(!probe.eof.load(Ordering::Acquire), "the Herdr 2 link ended");
    }
}

#[gpui::test]
fn a_link_lost_while_minimised_is_dialed_again(cx: &mut TestAppContext) {
    for shown in SHOWN {
        let (window, probe) = connected(cx, true, shown);
        let before = update(window, cx, |this, cx| {
            send(this, MINIMISE, cx);
            links(this)
        });
        lose_links(window, cx, &probe, "");
        let start = Instant::now();
        update(window, cx, |this, cx| {
            this.redial.enabled = true;
            this.poll_core_redial_at(start, cx);
            this.poll_core_redial_at(start + Duration::from_secs(1), cx);
        });
        wait_connected(window, cx, 3);
        update(window, cx, |this, cx| {
            let dialed = links(this);
            for (old, new) in before.iter().zip(&dialed) {
                assert_eq!((&old.0, old.1), (&new.0, new.1));
                assert_ne!(old.2, new.2, "{} was not dialed again", new.0);
            }
            send(this, RESTORE, cx);
            assert_eq!(links(this), dialed, "the return dialed once more");
        });
    }
}

/// The network was away for longer than the redial tries. The return starts
/// over, as on an iPad, and leaves the link that lived alone.
#[gpui::test]
fn a_return_dials_what_was_given_up_while_minimised(cx: &mut TestAppContext) {
    for (shown, automatic) in SHOWN.into_iter().flat_map(|s| [(s, true), (s, false)]) {
        let (window, probe) = connected(cx, true, shown);
        let before = update(window, cx, |this, cx| {
            send(this, MINIMISE, cx);
            links(this)
        });
        lose_links(window, cx, &probe, OTHER);
        let mut at = Instant::now();
        update(window, cx, |this, cx| {
            this.redial.enabled = true;
            for terminal in this.board.terminals_mut(&mut this.terminal) {
                terminal.reconnect.automatic = automatic;
                while terminal.reconnect.target == HOST && !terminal.redial.gave_up() {
                    at += Duration::from_secs(61);
                    terminal.redial.due(at);
                }
            }
            for _ in 0..3 {
                at += Duration::from_secs(61);
                this.poll_core_redial_at(at, cx);
            }
            assert_eq!(links(this), before, "dialed after giving up");
            send(this, RESTORE, cx);
            this.poll_core_redial_at(at, cx);
            this.poll_core_redial_at(at + Duration::from_secs(1), cx);
        });
        if automatic {
            wait_connected(window, cx, 3);
        }
        cx.run_until_parked();
        update(window, cx, |this, _| {
            for (old, new) in before.iter().zip(links(this)) {
                assert_eq!((&old.0, old.1), (&new.0, new.1));
                let dialed = automatic && new.0 == HOST;
                assert_eq!(old.2 != new.2, dialed, "{} {shown:?} {automatic}", new.0);
            }
        });
    }
}

/// Control Center or a click on another app and back: Inactive, then Active.
/// A Mac starts the attempts over for what was given up, as for a minimised
/// window, and leaves the link that lived alone; `Return: Tap reconnect` still
/// dials nothing, and an iPad changes nothing.
#[gpui::test]
fn an_active_after_inactive_dials_what_was_given_up_on_a_mac(cx: &mut TestAppContext) {
    let cases = SHOWN
        .into_iter()
        .flat_map(|s| [(s, true, true), (s, true, false), (s, false, true)]);
    for (shown, on_mac, automatic) in cases {
        let (window, probe) = connected(cx, on_mac, shown);
        let before = update(window, cx, |this, _| links(this));
        lose_links(window, cx, &probe, OTHER);
        let mut at = Instant::now();
        update(window, cx, |this, cx| {
            this.redial.enabled = true;
            for terminal in this.board.terminals_mut(&mut this.terminal) {
                terminal.reconnect.automatic = automatic;
                while terminal.reconnect.target == HOST && !terminal.redial.gave_up() {
                    at += Duration::from_secs(61);
                    terminal.redial.due(at);
                }
            }
            for _ in 0..3 {
                at += Duration::from_secs(61);
                this.poll_core_redial_at(at, cx);
            }
            assert_eq!(links(this), before, "dialed after giving up");
            send(this, [Phase::Inactive, Phase::Active], cx);
            this.poll_core_redial_at(at, cx);
            this.poll_core_redial_at(at + Duration::from_secs(1), cx);
        });
        let dials = on_mac && automatic;
        if dials {
            wait_connected(window, cx, 3);
        }
        cx.run_until_parked();
        update(window, cx, |this, _| {
            for (old, new) in before.iter().zip(links(this)) {
                assert_eq!((&old.0, old.1), (&new.0, new.1));
                let dialed = dials && new.0 == HOST;
                let case = format!("{} {shown:?} mac {on_mac} automatic {automatic}", new.0);
                assert_eq!(old.2 != new.2, dialed, "{case}");
            }
        });
    }
}

/// Background comes first for a closed window too, and leaves nothing
/// suspended for Disconnected to return early on.
#[gpui::test]
fn disconnected_after_background_ends_every_link_on_a_mac(cx: &mut TestAppContext) {
    for shown in SHOWN {
        let (window, probe) = connected(cx, true, shown);
        let readers = update(window, cx, |this, cx| {
            let readers = herdr1_readers(this);
            send(this, MINIMISE, cx);
            this.lifecycle(Phase::Disconnected, cx);
            assert_paused(this);
            readers
        });
        wait("a link outlived the scene", || {
            probe.eof.load(Ordering::Acquire) && readers.iter().all(|r| r.load(Ordering::Acquire))
        });
    }
}

/// What herdr-uikit does for a closed window: no Disconnected, GPUI removes
/// the window and with it the view.
#[gpui::test]
fn a_closed_mac_window_ends_every_link(cx: &mut TestAppContext) {
    for shown in SHOWN {
        let (window, probe) = connected(cx, true, shown);
        let readers = update(window, cx, |this, cx| {
            let readers = herdr1_readers(this);
            send(this, MINIMISE, cx);
            readers
        });
        assert_eq!(readers.len(), 2);
        // GPUI's test platform would keep the view as the active window's
        // text input.
        VisualTestContext::from_window(*window, cx).deactivate_window();
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap_or_else(|e| panic!("close: {e}"));
        cx.run_until_parked();
        wait("a link outlived the window", || {
            probe.eof.load(Ordering::Acquire) && readers.iter().all(|r| r.load(Ordering::Acquire))
        });
    }
}
