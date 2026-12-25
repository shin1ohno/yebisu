//! What tells one row from another at a glance: the agent's own mark and the
//! colour of the dot, in the sidebar, the rail and the Inbox.
use super::agent_menu::{end_herdr2, herdr2, settle};
use crate::{
    app::Smoke,
    settings::sidebar_view::SidebarView,
    shell::{herdr2_frame::CoreStatus, search::tests::terminal_at},
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, rgb, size};
use serde_json::json;
use sheprd_client::protocol::AgentStatus;
use std::sync::Arc;

/// The largest dot: the rail's are a little larger than the sidebar's.
const DOT: f32 = 12.;
const AGENTS: [(&str, &str, &str, &str); 3] = [
    ("t1", "claude-code", "done", "claude"),
    ("t2", "antigravity", "working", "agy"),
    ("t3", "some-new-agent", "working", "generic"),
];

fn drawn(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(selector.leak())
}

fn show(view: &Entity<Smoke>, cx: &mut VisualTestContext, rail: bool, list: SidebarView) {
    view.update(cx, |this, cx| {
        this.actions.board_hidden = rail;
        this.show_sidebar_view(list, cx);
        this.note_inbox_update();
        this.poll_inbox(cx);
        cx.notify();
    });
    settle(view, cx);
}

/// herdr-app #1685: every agent row has a mark, not only Claude's: its own
/// where yebisu knows the program, else the generic one.
#[gpui::test]
fn issue_1685_every_agent_has_its_mark_in_every_list(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "marks");
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("core"));
        let status = |(address, app, state, _): (&str, &str, &str, &str)| CoreStatus {
            address: address.into(),
            status: serde_json::from_value(json!({
                "app": app, "state": state, "title": format!("agent {address}"),
            }))
            .unwrap_or_else(|e| panic!("status: {e}")),
        };
        core.statuses_mailbox().publish(AGENTS.map(status).to_vec());
        cx.notify();
    });
    settle(&view, cx);
    for list in [SidebarView::Hosts, SidebarView::Inbox] {
        show(&view, cx, false, list);
        for (address, _, _, mark) in AGENTS {
            let row = format!(r"sidebar-core-agent-pro-dev-yebisu\u{{0}}{address}");
            let icon = drawn(cx, format!("{row}-agent-icon-{mark}"));
            assert!(icon.is_some(), "{list:?}: {address} has no {mark} mark");
        }
    }
    show(&view, cx, true, SidebarView::Hosts);
    for (address, _, _, mark) in AGENTS {
        let marks = (0..20)
            .filter(|index| drawn(cx, format!("rail-item-{index}-agent-icon-{mark}")).is_some())
            .count();
        assert_eq!(marks, 1, "rail: {address} has no {mark} mark");
    }
    end_herdr2(&view, cx, &root);
}

/// The colours of the dots painted inside `at`.
fn dots(cx: &mut VisualTestContext, at: Bounds<Pixels>) -> Vec<gpui::Background> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        quads
            .filter(|quad| {
                let inside = |low: Pixels, high: Pixels, from: f32, to: f32| {
                    f32::from(low) * scale - 1. <= from && to <= f32::from(high) * scale + 1.
                };
                let (left, top) = (quad.bounds.origin.x.0, quad.bounds.origin.y.0);
                let (width, height) = (quad.bounds.size.width.0, quad.bounds.size.height.0);
                width == height
                    && width <= DOT * scale + 1.
                    && inside(at.left(), at.right(), left, left + width)
                    && inside(at.top(), at.bottom(), top, top + height)
            })
            .map(|quad| quad.background)
            .collect()
    })
}

/// herdr-app #112: a space's row says in the wide sidebar and on the rail what
/// its agent does, and Working does not look like Idle.
#[gpui::test]
fn issue_112_a_space_row_shows_what_its_agent_does(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal_at(cx, "A", 1200.);
    cx.simulate_resize(size(px(1376.), px(1032.)));
    for (status, colour) in [
        (AgentStatus::Working, 0xebcb8b),
        (AgentStatus::Idle, 0x88c0d0),
        (AgentStatus::Done, 0xa3be8c),
        (AgentStatus::Blocked, 0xbf616a),
    ] {
        for rail in [false, true] {
            view.update(cx, |this, cx| {
                let shown = this.terminal.live.snapshot.as_ref();
                let mut shown = (**shown.unwrap_or_else(|| panic!("snapshot"))).clone();
                for agent in &mut shown.agents {
                    agent.agent_status = status;
                }
                this.terminal.live.snapshot = Some(Arc::new(shown));
                this.actions.board_hidden = rail;
                cx.notify();
            });
            cx.run_until_parked();
            let rows = if rail {
                ["rail-item-2", "rail-item-3"]
            } else {
                ["sidebar-space-A-w1-dot", "sidebar-space-A-w2-dot"]
            };
            for row in rows {
                let at = drawn(cx, row.into()).unwrap_or_else(|| panic!("{row} is not painted"));
                assert_eq!(dots(cx, at), [rgb(colour).into()], "{row}: {status:?}");
            }
        }
    }
}
