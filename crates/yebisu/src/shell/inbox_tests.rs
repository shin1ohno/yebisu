//! The Inbox in the app (docs/parity.md, F01 and F02): what the hosts say
//! reaches the model when it arrives, and the switch, the groups and the dots
//! are painted from it. The rules themselves are tested in `yebisu-parity`.
use crate::{
    app::Smoke,
    live::Live,
    settings::sidebar_view::SidebarView,
    shell::{HerdrKind, sidebar::AgentIdentity},
    terminal_view::TerminalView,
};
use gpui::{
    Entity, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, px,
    size,
};
use sheprd_client::{
    ClientEvent,
    protocol::{AgentStatus, ClientShellSnapshot},
};
use std::sync::Arc;

#[path = "inbox_tests/core.rs"]
mod core;
#[path = "inbox_tests/screen.rs"]
mod screen;
#[path = "inbox_tests/store.rs"]
mod store;

/// One agent of a test's Herdr 1 daemon.
pub(super) struct Agent<'a> {
    pub(super) pane: &'a str,
    pub(super) title: &'a str,
    pub(super) status: AgentStatus,
    pub(super) seq: u64,
}

pub(super) fn agent<'a>(pane: &'a str, title: &'a str, status: AgentStatus, seq: u64) -> Agent<'a> {
    Agent {
        pane,
        title,
        status,
        seq,
    }
}

/// What a connected daemon with `agents` says.
pub(super) fn snapshot(agents: &[Agent<'_>]) -> ClientShellSnapshot {
    let mut snap: ClientShellSnapshot = serde_json::from_str(crate::mock_peer::SNAPSHOT)
        .unwrap_or_else(|error| panic!("fixture: {error}"));
    let (first, pane) = (snap.agents[0].clone(), snap.panes[0].clone());
    snap.agents.clear();
    snap.panes.clear();
    for agent in agents {
        let mut row = first.clone();
        row.pane_id = agent.pane.into();
        row.title = Some(agent.title.into());
        row.agent_status = agent.status;
        row.state_change_seq = agent.seq;
        snap.agents.push(row);
        let mut shown = pane.clone();
        shown.pane_id = agent.pane.into();
        shown.label = None;
        snap.panes.push(shown);
    }
    snap
}

/// A window with no terminal of its own.
pub(super) fn window(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(1000.)));
    view.update(cx, |this, cx| {
        this.terminal.open = true;
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

/// The hidden Herdr 1 host `host` says `agents`; one timer tick follows.
pub(super) fn says(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    host: &str,
    agents: &[Agent<'_>],
) {
    view.update(cx, |this, cx| {
        let mut live = Live::default();
        live.connected = true;
        live.apply(ClientEvent::Snapshot(Arc::new(snapshot(agents))));
        let terminal = this.board.hidden.entry(host.to_owned()).or_insert_with(|| {
            let mut terminal = TerminalView::default();
            terminal.reconnect.target = host.to_owned();
            terminal
        });
        terminal.live = live;
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    cx.run_until_parked();
}

pub(super) fn tick(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| this.poll_inbox(cx));
    cx.run_until_parked();
}

/// `group: title` of every Inbox row, with `*` on unread ones, in order.
pub(super) fn rows(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |this, _| {
        this.inbox_sections()
            .into_iter()
            .flat_map(|(group, rows)| {
                rows.into_iter().map(move |row| {
                    let dot = if row.unread { "*" } else { "" };
                    format!("{}: {}{dot}", group.label(), row.title)
                })
            })
            .collect()
    })
}

pub(super) fn show_inbox(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.show_sidebar_view(SidebarView::Inbox, cx)
    });
    cx.run_until_parked();
}

pub(super) fn id(host: &str, kind: HerdrKind, pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: host.into(),
        kind,
        pane: pane.into(),
    }
}

pub(super) fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
}

/// A finger taps the middle of `selector`.
pub(super) fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
        .center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// The painted selectors of `ids`, top to bottom.
pub(super) fn painted(cx: &mut VisualTestContext, ids: &[&'static str]) -> Vec<&'static str> {
    let mut found = ids
        .iter()
        .filter_map(|id| cx.debug_bounds(id).map(|b| (f32::from(b.origin.y), *id)))
        .collect::<Vec<_>>();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, id)| id).collect()
}
