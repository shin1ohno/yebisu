//! A Herdr 2 host lists its spaces again once its link comes back. The owner
//! saw only the Herdr 1 spaces of a host after a reconnect, and the Herdr 2
//! ones only after making a new space (2026-11-29).
use crate::{
    app::Smoke,
    core_mock::{Host, paste::Probe},
    shell::{HerdrKind, herdr2_frame::sidebar::herdr2_hosts, sidebar::model::HostLink},
};
use gpui::{AppLifecyclePhase, Entity, TestAppContext};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

const HOST: &str = "private-core";

fn backend() -> sheprd_core_client::CoreBackend {
    crate::core_mock::recorded(false)
        .unwrap_or_else(|e| panic!("peer: {e}"))
        .0
}

/// The Herdr 2 entry the sidebar draws for `HOST`: its link and space ids.
fn rows(this: &Smoke) -> Option<(HostLink, Vec<String>)> {
    herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden_core)
        .into_iter()
        .find(|entry| entry.host == HOST)
        .map(|entry| {
            let spaces = entry.spaces.iter().map(|space| space.id.clone()).collect();
            (entry.link, spaces)
        })
}

/// The session list the Herdr 2 view of `HOST` would draw from, as the
/// sidebar reads it outside tests (no bootstrap row).
fn catalog(this: &Smoke) -> Vec<String> {
    this.terminal_for(HOST, HerdrKind::Herdr2)
        .and_then(|view| {
            let core = view.core.as_ref()?;
            Some(core.sessions(view.live.input_epoch))
        })
        .unwrap_or_default()
        .into_iter()
        .map(|row| row.name)
        .collect()
}

fn connected_rows(this: &Smoke) -> bool {
    catalog(this).iter().any(|name| name == "default")
        && rows(this).is_some_and(|(link, spaces)| {
            link == HostLink::Connected && spaces.iter().any(|id| id == "default")
        })
}

#[track_caller]
fn wait(view: &Entity<Smoke>, cx: &mut TestAppContext, what: &str, done: fn(&Smoke) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.poll_hidden(cx);
        done(this)
    }) {
        assert!(
            Instant::now() < deadline,
            "{what}: catalog {:?}, rows {:?}, status {:?}",
            view.update(cx, |this, _| catalog(this)),
            view.update(cx, |this, _| rows(this)),
            view.update(cx, |this, _| this.terminal.live.status.clone()),
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn connect_default(view: &Entity<Smoke>, cx: &mut TestAppContext) {
    let backend = backend();
    view.update(cx, |this, cx| {
        this.select_host(HOST);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(
        view,
        cx,
        "the first connection lists default",
        connected_rows,
    );
}

#[gpui::test]
fn a_return_lists_the_shown_hosts_spaces_again(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    connect_default(&view, cx);
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(backend());
        this.lifecycle(AppLifecyclePhase::Inactive, cx);
        this.lifecycle(AppLifecyclePhase::Background, cx);
        this.lifecycle(AppLifecyclePhase::Active, cx);
    });
    wait(&view, cx, "the return reconnects", |this| {
        this.terminal.live.connected
    });
    wait(
        &view,
        cx,
        "the reconnected host lists default",
        connected_rows,
    );
}

#[gpui::test]
fn a_return_lists_the_hidden_hosts_spaces_again(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    connect_default(&view, cx);
    // The same host's Herdr 1 is shown; its Herdr 2 view is hidden.
    view.update(cx, |this, cx| {
        this.select_host_kind(HOST, HerdrKind::Herdr1);
        let hidden = this
            .board
            .hidden_core
            .get_mut(HOST)
            .unwrap_or_else(|| panic!("the Herdr 2 view is not hidden"));
        hidden.core_test_backend = Some(backend());
        this.lifecycle(AppLifecyclePhase::Inactive, cx);
        this.lifecycle(AppLifecyclePhase::Background, cx);
        let (client, _) =
            crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("herdr1 peer: {e}"));
        this.terminal.test_client = Some(client);
        this.lifecycle(AppLifecyclePhase::Active, cx);
    });
    wait(&view, cx, "the hidden view reconnects", |this| {
        this.board
            .hidden_core
            .get(HOST)
            .is_some_and(|view| view.live.connected)
    });
    wait(
        &view,
        cx,
        "the reconnected hidden host lists default",
        connected_rows,
    );
}

/// The host's Herdr 2 link ends under the session (a lost SSH tunnel) while
/// its Herdr 1 is shown, and the user taps Reconnect: the Herdr 2 view is
/// dialed again with the Herdr 1 one, so the host lists its spaces without a
/// new space having to dial `default`.
#[gpui::test]
fn reconnect_after_a_lost_link_lists_the_hosts_herdr2_spaces(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    let (first, _) = Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.setup.hosts.push(HOST.into());
        this.select_host(HOST);
        this.connect_core_using(cx, move |_| Ok(first));
    });
    wait(
        &view,
        cx,
        "the first connection lists default",
        connected_rows,
    );
    view.update(cx, |this, _| this.select_host_kind(HOST, HerdrKind::Herdr1));
    probe.close.store(true, Ordering::Release);
    wait(&view, cx, "the hidden Herdr 2 link ends", |this| {
        this.board
            .hidden_core
            .get(HOST)
            .is_some_and(|view| !view.live.connected)
    });
    view.update(cx, |this, cx| {
        let (client, _) =
            crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("herdr1 peer: {e}"));
        this.terminal.test_client = Some(client);
        if let Some(hidden) = this.board.hidden_core.get_mut(HOST) {
            hidden.core_test_backend = Some(backend());
        }
        // The status bar's and the menu's Reconnect.
        this.reconnect_from_chrome(cx);
    });
    wait(&view, cx, "the Herdr 2 view is dialed again", |this| {
        this.board
            .hidden_core
            .get(HOST)
            .is_some_and(|view| view.live.connected)
    });
    wait(
        &view,
        cx,
        "the reconnected host lists default",
        connected_rows,
    );
}

/// Leaving a host keeps its Herdr 2 view connected (owner, 2026-12-06), so
/// its rows stay live and Reconnect has nothing to dial for it.
#[gpui::test]
fn leaving_a_host_keeps_its_herdr2_view_connected(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    connect_default(&view, cx);
    view.update(cx, |this, cx| {
        this.select_host_kind("other-host", HerdrKind::Herdr1);
        let hidden = this
            .board
            .hidden_core
            .get_mut(HOST)
            .unwrap_or_else(|| panic!("the Herdr 2 view is not hidden"));
        assert!(
            hidden.core.is_some(),
            "leaving the host stopped its session"
        );
        hidden.core_test_backend = Some(backend());
        let (client, _) =
            crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("herdr1 peer: {e}"));
        this.terminal.test_client = Some(client);
        this.reconnect_from_chrome(cx);
        assert!(
            this.board.hidden_core[HOST].core_test_backend.is_some(),
            "Reconnect dialed a connected view"
        );
    });
    wait(
        &view,
        cx,
        "the left host still lists default",
        connected_rows,
    );
}

/// A Herdr 2 view stopped on purpose is not dialed by Reconnect: Detach ends
/// its worker and tunnel, and that stays so after its host is left.
#[gpui::test]
fn reconnect_leaves_a_detached_herdr2_view(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    connect_default(&view, cx);
    view.update(cx, |this, cx| {
        this.detach_core();
        this.select_host_kind("other-host", HerdrKind::Herdr1);
        let hidden = this
            .board
            .hidden_core
            .get_mut(HOST)
            .unwrap_or_else(|| panic!("the Herdr 2 view is not hidden"));
        assert!(hidden.core.is_none(), "Detach left the session running");
        hidden.core_test_backend = Some(backend());
        let (client, _) =
            crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("herdr1 peer: {e}"));
        this.terminal.test_client = Some(client);
        this.reconnect_from_chrome(cx);
        let hidden = &this.board.hidden_core[HOST];
        assert!(hidden.core.is_none(), "Reconnect dialed the detached view");
        assert!(
            hidden.core_test_backend.is_some(),
            "a dial took the backend"
        );
    });
}
