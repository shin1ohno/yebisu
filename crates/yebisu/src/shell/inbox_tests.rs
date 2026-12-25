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

#[path = "inbox_tests/alerts.rs"]
mod alerts;
#[path = "inbox_tests/attention.rs"]
mod attention;
#[path = "inbox_tests/banner.rs"]
mod banner;
#[path = "inbox_tests/core.rs"]
mod core;
#[path = "inbox_tests/escape.rs"]
mod escape;
#[path = "inbox_tests/held.rs"]
mod held;
#[path = "inbox_tests/pins.rs"]
mod pins;
#[path = "inbox_tests/read.rs"]
mod read;
#[path = "inbox_tests/screen.rs"]
mod screen;
#[path = "inbox_tests/seen.rs"]
mod seen;
#[path = "inbox_tests/store.rs"]
mod store;
#[path = "inbox_tests/swipe.rs"]
mod swipe;
#[path = "inbox_tests/tabs.rs"]
mod tabs;
#[path = "inbox_tests/trouble.rs"]
mod trouble;

/// One agent of a test's Herdr 1 daemon.
pub(crate) struct Agent<'a> {
    pub(crate) pane: &'a str,
    pub(crate) title: &'a str,
    pub(crate) status: AgentStatus,
    pub(crate) seq: u64,
}

pub(crate) fn agent<'a>(pane: &'a str, title: &'a str, status: AgentStatus, seq: u64) -> Agent<'a> {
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
pub(crate) fn window(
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
pub(crate) fn says(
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

/// A connected Herdr 1 window of `width`. A narrow one asks the peer for one
/// pane by itself, and a tap before the answer is refused: the app polls on,
/// the fixture stops, so the answer is waited for here.
pub(super) fn narrow_at<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    width: f32,
) -> (
    Entity<Smoke>,
    crate::shell::search::tests::Receipts,
    &'a mut VisualTestContext,
) {
    let (view, receipts, cx) = crate::shell::search::tests::terminal_at(cx, host, width);
    crate::shell::search::tests::wait(&view, cx, "the first request is answered", |this| {
        this.terminal.navigating.is_none()
    });
    (view, receipts, cx)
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

/// A finger goes down on the middle of `selector`, moves by `dx` and `dy`
/// in steps and lifts.
pub(super) fn swipe(cx: &mut VisualTestContext, selector: &'static str, dx: f32, dy: f32) {
    let from = pull(cx, selector, dx, dy);
    touch(cx, TouchPhase::Ended, from + gpui::point(px(dx), px(dy)));
    cx.run_until_parked();
    // The row slides to its place.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    // GPUI lets the pan coast from the next frame on. Over a list or a row at
    // its edge the first step of the coast is its last; were it not, the next
    // touch would only stop the coast and the test would see nothing happen.
    for _ in 0..2 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

/// `swipe` without the lift; returns where the finger went down.
pub(super) fn pull(
    cx: &mut VisualTestContext,
    selector: &'static str,
    dx: f32,
    dy: f32,
) -> Point<Pixels> {
    let from = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
        .center();
    touch(cx, TouchPhase::Started, from);
    for step in 1..=4u8 {
        let part = f32::from(step) / 4.;
        let to = from + gpui::point(px(dx * part), px(dy * part));
        touch(cx, TouchPhase::Moved, to);
        cx.run_until_parked();
    }
    from
}
