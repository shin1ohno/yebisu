//! The painted switch, groups and dots, driven by a finger.
use super::*;
use crate::shell::search::tests as peer;

const A1: &str = "sidebar-agent-a-w1:p1";
const A2: &str = "sidebar-agent-a-w1:p2";
const B1: &str = "sidebar-agent-b-w1:p1";
const B2: &str = "sidebar-agent-b-w1:p2";
const GROUPS: [&str; 4] = [
    "inbox-group-needs-you",
    "inbox-group-done",
    "inbox-group-working",
    "inbox-group-idle",
];

fn two_hosts(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    says(
        view,
        cx,
        "a",
        &[
            agent("w1:p1", "Idle one", AgentStatus::Idle, 1),
            agent("w1:p2", "Asks", AgentStatus::Blocked, 1),
        ],
    );
    says(
        view,
        cx,
        "b",
        &[
            agent("w1:p1", "Builds", AgentStatus::Working, 1),
            agent("w1:p2", "Finished", AgentStatus::Done, 1),
        ],
    );
}

/// F01: a tap on Inbox shows every host's agents in the official groups; a
/// tap on Hosts brings the hosts and AGENTS back as they were.
#[gpui::test]
fn the_switch_shows_all_hosts_agents_in_four_groups_and_back(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    two_hosts(&view, cx);
    let agents = [A1, A2, B1, B2];
    let before = painted(cx, &agents);
    assert_eq!(before, [A2, B1, B2, A1], "AGENTS keeps its own order");
    assert!(painted(cx, &GROUPS).is_empty());
    assert!(cx.debug_bounds("sidebar-host-a").is_some());

    tap(cx, "sidebar-view-inbox");
    let mut order = GROUPS.to_vec();
    order.extend(agents);
    assert_eq!(
        painted(cx, &order),
        [GROUPS[0], A2, GROUPS[1], B2, GROUPS[2], B1, GROUPS[3], A1]
    );
    assert!(cx.debug_bounds("sidebar-host-a").is_none());

    tap(cx, "sidebar-view-hosts");
    assert_eq!(painted(cx, &agents), before);
    assert!(painted(cx, &GROUPS).is_empty());
    assert!(cx.debug_bounds("sidebar-host-a").is_some());
}

/// F01: the settings store writes the choice and a new start shows it.
#[gpui::test]
fn the_last_choice_is_a_setting(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    tap(cx, "sidebar-view-inbox");
    let values = view.read_with(cx, |this, _| this.settings_values());
    assert_eq!(values.sidebar_view, SidebarView::Inbox);
    assert!(cx.debug_bounds("inbox-empty").is_some());
}

/// F02: the dot is on the finished agent in both views, inside the row's
/// margin, and nowhere else.
#[gpui::test]
fn only_a_finished_agent_has_the_dot_in_both_views(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    two_hosts(&view, cx);
    let dots = [
        "sidebar-agent-a-w1:p1-unread",
        "sidebar-agent-a-w1:p2-unread",
        "sidebar-agent-b-w1:p1-unread",
        "sidebar-agent-b-w1:p2-unread",
    ];
    for inbox in [false, true] {
        if inbox {
            show_inbox(&view, cx);
        }
        assert_eq!(painted(cx, &dots), [dots[3]], "inbox: {inbox}");
        let (row, dot) = (cx.debug_bounds(B2), cx.debug_bounds(dots[3]));
        let (row, dot) = row.zip(dot).unwrap_or_else(|| panic!("row and dot"));
        assert!(dot.left() >= row.left() && dot.right() <= row.left() + px(16.));
        assert_eq!(dot.center().y, row.center().y);
    }
    assert!(cx.debug_bounds("sidebar-view-inbox-count").is_some());
}

/// F02: Herdr 1's daemon says Idle once anyone looked: the dot goes.
#[gpui::test]
fn the_dot_goes_when_another_client_looked(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    says(
        &view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 4)],
    );
    assert_eq!(rows(&view, cx), ["Done: One*"]);
    says(
        &view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Idle, 4)],
    );
    assert_eq!(rows(&view, cx), ["Idle: One"]);
    assert!(cx.debug_bounds("sidebar-view-inbox-count").is_none());
}

/// F02: the agent drawn in the open terminal is seen; one on a hidden host
/// is not, nor is anything while the window is not active.
#[gpui::test]
fn an_agent_in_front_of_the_person_is_never_unread(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    let id = id("A", HerdrKind::Herdr1, "w1:p1");
    let done = |view: &Entity<Smoke>, cx: &mut VisualTestContext, seq: u64, active: bool| {
        view.update(cx, |this, cx| {
            let snap = this.terminal.live.snapshot.clone();
            let mut snap = (*snap.unwrap_or_else(|| panic!("snapshot"))).clone();
            snap.agents[0].agent_status = AgentStatus::Done;
            snap.agents[0].state_change_seq = seq;
            this.terminal.live.snapshot = Some(Arc::new(snap));
            this.shell.inbox.note_window(active);
            this.note_inbox_update();
            this.poll_inbox(cx);
            this.unread_agents().contains(&id)
        })
    };
    assert!(done(&view, cx, 100, false), "nobody looks");
    assert!(!done(&view, cx, 101, true), "it is in front of the person");
}

/// F01: the compact drawer has the same switch and list.
#[gpui::test]
fn the_compact_drawer_shows_the_same_inbox(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 320.);
    two_hosts(&view, cx);
    tap(cx, "shell-compact-menu");
    tap(cx, "sidebar-view-inbox");
    assert_eq!(painted(cx, &GROUPS), GROUPS);
    assert_eq!(painted(cx, &[A1, A2, B1, B2]), [A2, B2, B1, A1]);
}

/// F01: a tap on a row opens that agent, once, through the sidebar's route.
#[gpui::test]
fn a_tap_on_an_inbox_row_opens_its_agent_once(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal(cx);
    tick(&view, cx);
    show_inbox(&view, cx);
    peer::requests(&receipts);
    tap(cx, "sidebar-agent-A-w1:p1");
    let requests = peer::requests(&receipts);
    assert_eq!(
        requests.iter().filter(|r| r.contains("w1:p1")).count(),
        1,
        "{requests:?}"
    );
}

/// A host that is not connected has no rows; back again, it has its own.
#[gpui::test]
fn a_disconnected_hosts_agents_leave_the_inbox(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    two_hosts(&view, cx);
    view.update(cx, |this, cx| {
        if let Some(terminal) = this.board.hidden.get_mut("a") {
            terminal.live.connected = false;
        }
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    assert_eq!(rows(&view, cx), ["Done: Finished*", "Working: Builds"]);
    two_hosts(&view, cx);
    assert_eq!(rows(&view, cx).len(), 4);
}

/// F01: the rail's button shows the count and expands the sidebar to the
/// Inbox.
#[gpui::test]
fn the_rails_button_expands_to_the_inbox(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    two_hosts(&view, cx);
    assert!(cx.debug_bounds("rail-inbox").is_none());
    view.update(cx, |this, cx| {
        this.actions.board_hidden = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("rail-inbox-count").is_some());
    tap(cx, "rail-inbox");
    assert_eq!(painted(cx, &GROUPS), GROUPS);
    assert!(cx.debug_bounds("rail-inbox").is_none());
    assert!(cx.debug_bounds("inbox-drawer").is_none());
}

/// F01: a window too narrow for the sidebar opens the list over the
/// terminal; a tap beside it, or on an agent, closes it.
#[gpui::test]
fn a_narrow_windows_rail_opens_the_inbox_over_the_terminal(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal_at(cx, "A", 420.);
    tick(&view, cx);
    tap(cx, "rail-inbox");
    assert!(cx.debug_bounds("inbox-drawer").is_some());
    assert!(cx.debug_bounds("inbox-group-needs-you").is_some());
    view.update(cx, |this, _| {
        this.shell.inbox.note_window(true);
        assert!(this.viewed_agents().is_empty(), "the list covers it");
    });
    let drawer = cx.debug_bounds("inbox-drawer").unwrap_or_default();
    let beside = gpui::point(drawer.right() + px(10.), drawer.center().y);
    touch(cx, TouchPhase::Started, beside);
    touch(cx, TouchPhase::Ended, beside);
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-drawer").is_none());

    tap(cx, "rail-inbox");
    peer::requests(&receipts);
    tap(cx, "sidebar-agent-A-w1:p1");
    assert_eq!(
        peer::requests(&receipts)
            .iter()
            .filter(|r| r.contains("w1:p1"))
            .count(),
        1
    );
    assert!(cx.debug_bounds("inbox-drawer").is_none());
}

/// Settings › Sidebar › Side: the list opens beside the rail there too.
#[gpui::test]
fn issue_1731_a_right_rail_opens_the_inbox_beside_it(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal_at(cx, "A", 420.);
    view.update(cx, |this, cx| {
        this.look.sidebar_side = crate::layout::SidebarSide::Right;
        cx.notify();
    });
    tick(&view, cx);
    let rail = px(420. - crate::layout::RAIL_WIDTH);
    let button = cx.debug_bounds("rail-inbox").unwrap_or_default();
    assert!(button.left() >= rail, "{button:?} is not in a right rail");
    tap(cx, "rail-inbox");
    let drawer = cx.debug_bounds("inbox-drawer").unwrap_or_default();
    assert_eq!(drawer.right(), rail - px(crate::layout::RULE));
    assert_eq!(drawer.size.width, px(crate::layout::SIDEBAR_WIDTH));
    let beside = gpui::point(drawer.left() - px(10.), drawer.center().y);
    touch(cx, TouchPhase::Started, beside);
    touch(cx, TouchPhase::Ended, beside);
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-drawer").is_none());
}
