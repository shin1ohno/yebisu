//! The + of a machine row (F27): one tap, one space, on that machine.
use super::add_kind;
use crate::{
    app::Smoke,
    hosts::HostName,
    observation::Observation,
    palette::tests::support::connected,
    shell::{
        HerdrKind,
        close_ask::tests::{bounds, draw, tap, tap_at},
        sidebar::model::{HostLink, OfflineReason},
        sidebar_list::{HostConnection, ListHost},
    },
};
use gpui::{Entity, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, px, size};
use std::{
    sync::mpsc::{Receiver, sync_channel},
    time::{Duration, Instant},
};

/// Two taps in this time are surely a double tap.
const QUICK: Duration = Duration::from_millis(200);

fn host(connections: &[(HerdrKind, bool)], selected: bool) -> ListHost {
    ListHost {
        name: HostName::new("sandbox"),
        connections: connections
            .iter()
            .map(|&(kind, up)| HostConnection {
                kind,
                link: if up {
                    HostLink::Connected
                } else {
                    HostLink::Offline(OfflineReason::NotConnected)
                },
            })
            .collect(),
        selected,
    }
}

/// The requests the app issues, from the action records: the fixture's
/// client does not send a method its peer never offered
/// (`footer_tests/new_space.rs`).
fn record(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Receiver<serde_json::Value> {
    let (sender, records) = sync_channel(256);
    view.update(cx, |this, _| {
        this.observation = Observation::injected(sender);
    });
    records
}

fn created(records: &Receiver<serde_json::Value>) -> usize {
    records
        .try_iter()
        .filter(|record| record["kind"] == "action" && record["method"] == "workspace.create")
        .count()
}

/// The fixture's Herdr 1 does not offer `workspace.create`; a real one does.
fn offer_workspace(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        this.terminal.live.methods.push("workspace.create".into());
        if let Ok(mut inbox) = this.terminal.link.inbox.lock() {
            inbox.methods.push("workspace.create".into());
        }
    });
}

#[test]
fn f27_the_plus_uses_the_herdr_that_answers() {
    use HerdrKind::{Herdr1, Herdr2};
    let cases = [
        (host(&[(Herdr1, true)], true), Some(Herdr1)),
        (host(&[(Herdr2, true)], false), Some(Herdr2)),
        (host(&[(Herdr1, true), (Herdr2, true)], true), Some(Herdr1)),
        (host(&[(Herdr1, true), (Herdr2, true)], false), Some(Herdr2)),
        (
            host(&[(Herdr1, true), (Herdr2, false)], false),
            Some(Herdr1),
        ),
        (host(&[(Herdr1, false)], true), None),
        (host(&[], false), None),
    ];
    for (host, kind) in cases {
        assert_eq!(add_kind(&host, Herdr1), kind, "{host:?}");
    }
}

/// Wide and in the compact drawer, one tap asks the machine for one space
/// and no sheet opens.
#[gpui::test]
fn f27_one_tap_starts_one_space_on_herdr1(cx: &mut TestAppContext) {
    for compact in [false, true] {
        let (view, cx, _wire) = connected(cx, false);
        let records = record(&view, cx);
        offer_workspace(&view, cx);
        if compact {
            cx.simulate_resize(size(px(320.), px(834.)));
            draw(&view, cx);
            tap(&view, cx, "shell-compact-menu");
        }
        assert_eq!(created(&records), 0);
        tap(&view, cx, "sidebar-host-add-sandbox");
        assert!(!view.read_with(cx, |this, _| this.new_space_open()));
        assert_eq!(created(&records), 1, "compact {compact}");
        if compact {
            assert!(
                bounds(cx, "shell-compact-sidebar").is_none(),
                "the drawer closes, so the new space shows"
            );
        }
    }
}

/// The second tap of a double tap starts nothing, and never reconnects the
/// machine.
#[gpui::test]
fn f27_a_double_tap_starts_one_space(cx: &mut TestAppContext) {
    // Taps further apart are two taps, for a person as on a busy machine.
    for _ in 0..20 {
        let (view, cx, _wire) = connected(cx, false);
        let records = record(&view, cx);
        offer_workspace(&view, cx);
        draw(&view, cx);
        assert_eq!(created(&records), 0);
        let generation = view.read_with(cx, |this, _| this.terminal.link.generation);
        let at = bounds(cx, "sidebar-host-add-sandbox")
            .unwrap_or_else(|| panic!("no +"))
            .center();
        let first = Instant::now();
        tap_at(cx, at);
        tap_at(cx, at);
        if first.elapsed() > QUICK {
            continue;
        }
        assert_eq!(created(&records), 1);
        view.read_with(cx, |this, _| {
            assert_eq!(this.terminal.link.generation, generation);
            assert!(this.terminal.live.connected);
        });
        return;
    }
    panic!("no two taps were quick enough");
}

/// A saved machine without a connection keeps its row and its +, which
/// opens New space with that machine chosen.
#[gpui::test]
fn f27_an_offline_machine_stays_listed_and_opens_new_space_for_it(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    view.update(cx, |this, cx| {
        this.setup.hosts = vec!["sandbox".into(), "far-away".into()];
        cx.notify();
    });
    draw(&view, cx);
    assert!(bounds(cx, "sidebar-host-far-away").is_some(), "listed");
    tap(&view, cx, "sidebar-host-add-far-away");
    view.read_with(cx, |this, _| {
        assert!(this.new_space_open());
        assert_eq!(this.shell.herdr2.new_space_host(), Some("far-away"));
        assert_eq!(
            this.terminal.reconnect.target, "sandbox",
            "choosing changes nothing yet"
        );
    });
}

/// Herdr 2: one tap writes one space into the machine's document.
#[gpui::test]
fn f27_one_tap_starts_one_space_on_herdr2(cx: &mut TestAppContext) {
    let (view, cx, _wire, peer) = crate::shell::close_ask::tests::document(cx);
    let spaces = || peer.doc().doc().0["spaces"].as_array().map_or(0, Vec::len);
    assert_eq!(spaces(), 2);
    tap(&view, cx, "sidebar-host-add-pro-dev");
    assert!(!view.read_with(cx, |this, _| this.new_space_open()));
    let until = Instant::now() + Duration::from_secs(10);
    while spaces() != 3 {
        assert!(Instant::now() < until, "no new space");
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let settle = Instant::now() + Duration::from_millis(500);
    while Instant::now() < settle {
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(spaces(), 3, "one tap, one space");
}

/// The second tap of a quick double tap is no second space, on Herdr 2 too,
/// where no command is pending in between.
#[gpui::test]
fn f27_a_quick_double_tap_is_one_space_on_herdr2(cx: &mut TestAppContext) {
    let (view, cx, _wire, peer) = crate::shell::close_ask::tests::document(cx);
    let spaces = || peer.doc().doc().0["spaces"].as_array().map_or(0, Vec::len);
    draw(&view, cx);
    let at = bounds(cx, "sidebar-host-add-pro-dev")
        .unwrap_or_else(|| panic!("no +"))
        .center();
    cx.executor().advance_clock(Duration::from_secs(1));
    for phase in [TouchPhase::Started, TouchPhase::Ended].repeat(2) {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    let settle = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settle {
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(spaces(), 3, "a double tap is one tap");
}

/// A connected machine that cannot start a space now says why; its
/// connection, and what is on screen, stay.
#[gpui::test]
fn f27_a_connected_machine_is_never_dialled_again(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    let generation = view.read_with(cx, |this, _| this.terminal.link.generation);
    // The fixture's Herdr 1 does not offer `workspace.create`.
    tap(&view, cx, "sidebar-host-add-sandbox");
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.link.generation, generation);
        assert!(this.terminal.live.connected);
        assert!(
            this.terminal.live.status.contains("does not advertise"),
            "{}",
            this.terminal.live.status
        );
    });
    // Nor while a command is on its way there.
    let records = record(&view, cx);
    offer_workspace(&view, cx);
    view.update(cx, |this, _| {
        this.terminal.navigating = Some(crate::board::Navigation {
            boot: this.close_shown().boot,
            revision: 0,
            target: crate::board::Target::Command,
            request: "on-its-way".into(),
        });
    });
    let at = bounds(cx, "sidebar-host-add-sandbox")
        .unwrap_or_else(|| panic!("no +"))
        .center();
    // Later than a double tap, as GPUI counts taps on the real clock.
    std::thread::sleep(Duration::from_millis(600));
    tap_at(cx, at);
    assert_eq!(created(&records), 0);
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.link.generation, generation);
        assert!(this.terminal.live.connected);
    });
}
