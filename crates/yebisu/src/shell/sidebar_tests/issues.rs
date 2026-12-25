//! Reports about the official app's sidebar that apply here
//! (docs/parity/issues.json), one test each.
use super::*;
use crate::{app::Smoke, settings::agent_groups::AgentGroups, shell::search::tests as peer};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use sheprd_client::protocol::ClientShellSnapshot;
use std::sync::Arc;

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not painted"))
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = bounds(cx, id).center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
}

fn take(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut ClientShellSnapshot),
) {
    view.update(cx, |this, cx| {
        let snap = this.terminal.live.snapshot.clone();
        let mut snap = (*snap.unwrap_or_else(|| panic!("snapshot"))).clone();
        change(&mut snap);
        this.terminal.live.snapshot = Some(Arc::new(snap));
        cx.notify();
    });
    cx.run_until_parked();
}

const SPACE: &str = "sidebar-space-A-w1";
const AGENT: &str = "sidebar-agent-A-w1:p1";
const HEADING: &str = "sidebar-section-hosts";

#[gpui::test]
fn issue_2131_the_hosts_section_folds_and_stays_folded(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    let before = bounds(cx, AGENT).top();
    click(cx, HEADING);
    assert!(cx.debug_bounds(SPACE).is_none());
    assert!(bounds(cx, AGENT).top() < before, "AGENTS moved up");
    let values = view.read_with(cx, |this, _| this.settings_values());
    assert!(values.hosts_folded, "the settings store keeps it");
    // A search still finds what is folded away.
    view.update(cx, |this, cx| {
        this.set_sidebar_filter("repo");
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(SPACE).is_some());
    view.update(cx, |this, cx| {
        this.clear_sidebar_filter();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(SPACE).is_none());
    click(cx, HEADING);
    assert!(cx.debug_bounds(SPACE).is_some());
}

/// The space's name is on the second line: its length moves nothing.
#[gpui::test]
fn issue_617_a_long_space_name_takes_no_room_from_the_agent(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    let mut names = Vec::new();
    for space in ["x", "client-projects-with-a-long-name"] {
        take(&view, cx, |snap| {
            snap.workspaces[0].label = space.into();
            snap.agents[0].title = Some("finance: invoice-analysis".into());
            for pane in &mut snap.panes {
                pane.label = None;
            }
        });
        names.push(bounds(cx, "sidebar-agent-A-w1:p1-name"));
        let shown = view.update(cx, |this, _| {
            let rows = this.sidebar_rows("");
            let line = rows.agents.iter().find(|l| l.row.identity.pane == "w1:p1");
            line.map(|line| line.shown.clone())
        });
        assert_eq!(shown.as_deref(), Some("finance: invoice-analysis"));
    }
    assert_eq!(names[0], names[1]);
    assert!(names[0].size.width > px(100.));
}

#[gpui::test]
fn issue_976_the_current_space_stays_in_view(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    let focus = |view: &Entity<Smoke>, cx: &mut VisualTestContext, space: usize| {
        take(view, cx, |snap| {
            let first = snap.workspaces[0].clone();
            snap.workspaces = (1..=16)
                .map(|n| {
                    let mut next = first.clone();
                    next.workspace_id = format!("w{n}");
                    next.number = n;
                    next
                })
                .collect();
            snap.focused_workspace_id = Some(format!("w{space}"));
        });
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    let inside = |cx: &mut VisualTestContext, id: &'static str| {
        let (row, list) = (bounds(cx, id), bounds(cx, "shell-sidebar-list"));
        row.top() >= list.top() && row.bottom() <= list.bottom()
    };
    let last = "sidebar-space-A-w16";
    focus(&view, cx, 1);
    assert!(!inside(cx, last));
    focus(&view, cx, 16);
    assert!(inside(cx, last), "a new space is shown");
    cx.simulate_resize(size(px(1200.), px(500.)));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(inside(cx, last), "also in a shorter list");
    view.update(cx, |this, cx| {
        let scroll = &this.shell.rename.sidebar_scroll;
        scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    });
    cx.run_until_parked();
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(!inside(cx, last), "a person who scrolls away stays there");
}

#[gpui::test]
fn issue_757_command_b_opens_and_closes_the_compact_drawer(cx: &mut TestAppContext) {
    // The window was so narrow that it forced the rail before it was compact.
    let (view, receipts, cx) = peer::terminal_at(cx, "A", 420.);
    view.read_with(cx, |this, _| assert!(this.sidebar_forced_rail()));
    cx.simulate_resize(size(px(320.), px(1000.)));
    cx.run_until_parked();
    while receipts.try_recv().is_ok() {}
    for open in [true, false] {
        view.update(cx, |this, cx| {
            let hidden = this.actions.board_hidden;
            this.run_action(sheprd_commands::Command::ToggleSidebar)
                .unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(this.actions.board_hidden, hidden, "the choice stays");
            assert!(!this.chrome_state().sidebar_forced, "the menus offer it");
            cx.notify();
        });
        cx.run_until_parked();
        let drawn = cx.debug_bounds("shell-compact-sidebar").is_some();
        assert_eq!(drawn, open);
    }
    let resized = receipts.try_iter().any(|message| {
        matches!(
            message,
            sheprd_client::protocol::ClientMessage::ClientShellResize { .. }
        )
    });
    assert!(!resized, "the terminal kept its size");
}

#[test]
fn issue_964_agents_group_by_host_or_name_in_their_own_order() {
    use SidebarStatus::{Done, Idle, NeedsYou, Working};
    use model::{AgentLine, HostEntry, HostLink};
    let host = |name: &str, agents: &[(&str, SidebarStatus)]| {
        let mut entry = HostEntry::new(name, HerdrKind::Herdr1, HostLink::Connected);
        entry.agents = agents
            .iter()
            .map(|(agent, status)| AgentLine {
                row: row(name, agent, agent, *status, 0),
                shown: (*agent).into(),
                space: None,
                space_id: None,
                tab_name: None,
                notes: Default::default(),
            })
            .collect();
        entry
    };
    let hosts = [
        host("mini", &[("ss: deploy", Idle), ("notes", Done)]),
        host("pro", &[("ss: audit", NeedsYou), ("build", Working)]),
    ];
    let grouped = |by| {
        let lines = model::agents_list(&hosts);
        let name = |host: &str| HostName::new(host);
        grouping::group(lines, by, &hosts, name)
            .into_iter()
            .map(|(heading, lines)| {
                let lines = lines.into_iter().map(|line| line.shown).collect::<Vec<_>>();
                format!("{}: {}", heading.unwrap_or_default(), lines.join(", "))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        grouped(AgentGroups::None),
        [": ss: audit, build, notes, ss: deploy"]
    );
    assert_eq!(
        grouped(AgentGroups::Machine),
        ["mini: notes, ss: deploy", "pro: ss: audit, build"]
    );
    assert_eq!(
        grouped(AgentGroups::Name),
        ["ss: ss: audit, ss: deploy", "build: build", "notes: notes"]
    );
}

/// With a grouping chosen the headings are painted over their agents.
#[gpui::test]
fn issue_964_the_groups_are_drawn_under_headings(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    assert!(cx.debug_bounds("sidebar-agent-group-0").is_none());
    view.update(cx, |this, cx| {
        this.shell.sidebar.agent_groups = AgentGroups::Space;
        cx.notify();
    });
    cx.run_until_parked();
    let first = bounds(cx, "sidebar-agent-group-0");
    let second = bounds(cx, "sidebar-agent-group-1");
    // Each heading has its text and stands over its own space's agent.
    for (heading, agent) in [(first, AGENT), (second, "sidebar-agent-A-w2:p2")] {
        let text = px(crate::shell::style::text::SMALL);
        assert!(heading.size.height > text, "{heading:?}");
        assert!(heading.bottom() <= bounds(cx, agent).top(), "{agent}");
    }
    assert!(bounds(cx, AGENT).bottom() <= second.top());
}
