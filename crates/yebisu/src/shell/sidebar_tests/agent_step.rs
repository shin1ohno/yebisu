//! Next Agent and Previous Agent follow AGENTS as it is drawn.
use super::steps::step;
use super::*;
use crate::{
    app::Smoke,
    board::Target,
    shell::search::tests::{Receipts, connect, requests},
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use model::AgentLine;
use sheprd_client::protocol::AgentStatus;
use sheprd_commands::Command;
use std::sync::Arc;

fn lines(names: &[&str]) -> Vec<AgentLine> {
    names
        .iter()
        .map(|name| AgentLine {
            row: row("h", name, name, SidebarStatus::Idle, 0),
            shown: (*name).into(),
            space: None,
            space_id: None,
            tab_name: None,
            notes: Default::default(),
        })
        .collect()
}

/// The agents visited by `times` steps from `from`.
fn walk(lines: &[AgentLine], from: &str, command: Command, times: usize) -> Vec<String> {
    let mut shown = row("h", from, from, SidebarStatus::Idle, 0).identity;
    (0..times)
        .map(|_| {
            let next = step(lines, Some(&shown), command).unwrap_or_else(|e| panic!("{e}"));
            shown = next.row.identity.clone();
            next.shown.clone()
        })
        .collect()
}

#[test]
fn issue_1961_next_agent_visits_every_agent_of_another_machine() {
    let names = ["L1", "L2", "L3", "L4", "R1", "R2", "R3", "R4", "R5", "R6"];
    let list = lines(&names);
    let expected = ["R1", "R2", "R3", "R4", "R5", "R6", "L1", "L2", "L3", "L4"];
    assert_eq!(walk(&list, "L4", Command::NextAgent, 10), expected);
    assert_eq!(walk(&list, "L1", Command::PreviousAgent, 1), ["R6"]);
    assert_eq!(walk(&list, "R2", Command::NextAgent, 1), ["R3"]);
}

#[test]
fn issue_1518_a_helper_with_a_row_has_its_own_turn() {
    let list = lines(&["P", "H", "O"]);
    assert_eq!(walk(&list, "H", Command::NextAgent, 3), ["O", "P", "H"]);
    assert_eq!(walk(&list, "H", Command::PreviousAgent, 3), ["P", "O", "H"]);
    let list = lines(&["O", "P", "H"]);
    assert_eq!(walk(&list, "H", Command::NextAgent, 3), ["O", "P", "H"]);
    // A plain shell in front has no row: the round starts at an end.
    assert_eq!(walk(&list, "shell", Command::NextAgent, 1), ["O"]);
    assert_eq!(walk(&list, "shell", Command::PreviousAgent, 1), ["H"]);
    assert!(step(&[], None, Command::NextAgent).is_err());
}

/// Hosts A and B on their own peers, each with agents `w1:p1` and `w2:p2`.
fn two_hosts(cx: &mut TestAppContext) -> (Entity<Smoke>, [Receipts; 2], &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let a = connect(&view, cx, "A");
    let b = connect(&view, cx, "B");
    (view, [a, b], cx)
}

/// Host and pane of the painted agent rows, top to bottom.
fn painted(cx: &mut VisualTestContext) -> Vec<(&'static str, &'static str)> {
    let rows = [
        ("A", "w1:p1", "sidebar-agent-A-w1:p1"),
        ("A", "w2:p2", "sidebar-agent-A-w2:p2"),
        ("B", "w1:p1", "sidebar-agent-B-w1:p1"),
        ("B", "w2:p2", "sidebar-agent-B-w2:p2"),
    ];
    let mut found = rows
        .into_iter()
        .filter_map(|(host, pane, id)| Some((cx.debug_bounds(id)?.top(), (host, pane))))
        .collect::<Vec<_>>();
    found.sort_by(|a, b| f32::from(a.0).total_cmp(&f32::from(b.0)));
    found.into_iter().map(|(_, row)| row).collect()
}

fn press(view: &Entity<Smoke>, cx: &mut VisualTestContext, keys: &str) {
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.terminal.navigating = None;
            this.terminal_focus.focus(window, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Where the last key went: the host in front and the pane asked for.
fn went(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, Option<String>) {
    view.read_with(cx, |this, _| {
        let asked = this.terminal.navigating.as_ref();
        let pane = asked.and_then(|asked| match &asked.target {
            Target::Agent(pane) => Some(pane.clone()),
            _ => None,
        });
        (this.terminal.reconnect.target.clone(), pane)
    })
}

/// Runs the command of a palette row or of the host's own key.
fn run(view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command) {
    view.update(cx, |this, cx| {
        this.terminal.navigating = None;
        this.run_agent_command(command, cx)
            .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    });
    cx.run_until_parked();
}

/// From the agent in front of either host the two commands go to the rows below
/// and above it, as painted; the rows.
fn stepped(
    view: &Entity<Smoke>,
    receipts: &[Receipts; 2],
    cx: &mut VisualTestContext,
) -> Vec<(&'static str, &'static str)> {
    for host in ["A", "B"] {
        for back in [false, true] {
            view.update(cx, |this, cx| {
                this.terminal.navigating = None;
                for terminal in this.board.hidden.values_mut() {
                    terminal.navigating = None;
                }
                this.select_host(host);
                cx.notify();
            });
            cx.run_until_parked();
            let order = painted(cx);
            let count = order.len();
            let front = view.read_with(cx, |this, _| {
                let snapshot = crate::board::snapshot(&this.terminal.live);
                snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone())
            });
            let mut rows = order.iter();
            let at = rows.position(|row| Some(row.1) == front.as_deref() && row.0 == host);
            let next = match (at, back) {
                (Some(at), false) => (at + 1) % count,
                (Some(at), true) => (at + count - 1) % count,
                (None, false) => 0,
                (None, true) => count - 1,
            };
            let command = if back {
                Command::PreviousAgent
            } else {
                Command::NextAgent
            };
            run(view, cx, command);
            let (to, pane) = order[next];
            let expected = (to.to_owned(), Some(pane.to_owned()));
            assert_eq!(went(view, cx), expected, "{order:?} from {host} {front:?}");
            let seen = receipts.iter().flat_map(requests).collect::<Vec<_>>();
            assert_eq!(seen.len(), 1, "one move: {seen:?}");
            assert!(seen[0].contains(pane), "{seen:?}");
        }
    }
    painted(cx)
}

/// The commands step through the painted rows. They have no key of their own:
/// the official app's Cmd-[ and Cmd-] are Back and Forward.
#[gpui::test]
fn issue_167_the_commands_step_to_the_next_agent(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = two_hosts(cx);
    let order = painted(cx);
    let front = view.update(cx, |this, _| {
        let rows = this.sidebar_rows("").agents;
        rows.iter()
            .position(|line| this.agent_in_front(&line.row.identity))
    });
    let front = front.unwrap_or_else(|| panic!("an agent in front"));
    for (command, at) in [
        (Command::NextAgent, (front + 1) % 4),
        (Command::PreviousAgent, (front + 3) % 4),
    ] {
        view.update(cx, |this, _| this.select_host(order[front].0));
        run(&view, cx, command);
        let (host, pane) = order[at];
        let expected = (host.into(), Some(pane.into()));
        assert_eq!(went(&view, cx), expected, "{command:?}");
        let listed = crate::actions::catalog(&Default::default());
        let row = listed.iter().find(|row| row.info.command == command);
        let row = row.unwrap_or_else(|| panic!("{command:?} is in the palette"));
        assert!(row.shortcuts.is_empty(), "{:?}", row.shortcuts);
    }
    for keys in ["cmd-[", "cmd-]"] {
        view.update(cx, |this, _| this.select_host(order[front].0));
        press(&view, cx, keys);
        let stayed = (order[front].0.to_owned(), None);
        assert_eq!(went(&view, cx), stayed, "{keys} moves to no agent");
    }
}

/// Grouped, in the Inbox and under a filter the rows are drawn in other
/// orders: the steps follow what is drawn.
#[gpui::test]
fn the_steps_follow_groups_the_inbox_and_a_filter(cx: &mut TestAppContext) {
    use crate::settings::{agent_groups::AgentGroups, sidebar_view::SidebarView};
    let (view, receipts, cx) = two_hosts(cx);
    // B's agents come first by their state, A's by their machine.
    view.update(cx, |this, cx| {
        for (host, states) in [
            ("A", [AgentStatus::Idle, AgentStatus::Working]),
            ("B", [AgentStatus::Blocked, AgentStatus::Done]),
        ] {
            let hidden = this.board.hidden.get_mut(host);
            let terminal = hidden.unwrap_or(&mut this.terminal);
            let snap = terminal.live.snapshot.clone();
            let mut snap = (*snap.unwrap_or_else(|| panic!("snapshot"))).clone();
            for (agent, state) in snap.agents.iter_mut().zip(states) {
                agent.agent_status = state;
                agent.state_change_seq += 100;
            }
            terminal.live.snapshot = Some(Arc::new(snap));
        }
        this.note_inbox_update();
        this.poll_inbox(cx);
        cx.notify();
    });
    cx.run_until_parked();
    let plain = stepped(&view, &receipts, cx);
    assert_eq!(plain[0].0, "B");
    let set = |cx: &mut VisualTestContext, change: &dyn Fn(&mut Smoke)| {
        view.update(cx, |this, cx| {
            change(this);
            cx.notify();
        });
        cx.run_until_parked();
    };
    set(cx, &|this| {
        this.shell.sidebar.agent_groups = AgentGroups::Machine
    });
    let grouped = stepped(&view, &receipts, cx);
    assert_eq!(grouped[0].0, "A");
    set(cx, &|this| {
        this.shell.sidebar.agent_groups = AgentGroups::None
    });
    set(cx, &|this| this.set_sidebar_filter("B"));
    let filtered = stepped(&view, &receipts, cx);
    assert!(!filtered.is_empty() && filtered.iter().all(|(host, _)| *host == "B"));
    set(cx, &|this| this.clear_sidebar_filter());
    set(cx, &|this| this.shell.sidebar.view = SidebarView::Inbox);
    let inbox = stepped(&view, &receipts, cx);
    assert_eq!(inbox.len(), 4, "{inbox:?}");
    assert_ne!(inbox, plain, "the Inbox has an order of its own");
}
