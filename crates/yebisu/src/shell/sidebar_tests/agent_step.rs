//! Next Agent and Previous Agent follow AGENTS as it is drawn.
use super::steps::step;
use super::*;
use crate::{
    app::Smoke,
    board::Target,
    shell::search::tests::{Receipts, connect},
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use model::AgentLine;
use sheprd_commands::Command;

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

/// The official app's brackets step through the same rows.
#[gpui::test]
fn issue_167_the_brackets_step_to_the_next_agent(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = two_hosts(cx);
    let order = painted(cx);
    let front = view.update(cx, |this, _| {
        let rows = this.sidebar_rows("").agents;
        rows.iter()
            .position(|line| this.agent_in_front(&line.row.identity))
    });
    let front = front.unwrap_or_else(|| panic!("an agent in front"));
    for (keys, at) in [("cmd-]", (front + 1) % 4), ("cmd-[", (front + 3) % 4)] {
        view.update(cx, |this, _| this.select_host(order[front].0));
        press(&view, cx, keys);
        let (host, pane) = order[at];
        assert_eq!(went(&view, cx), (host.into(), Some(pane.into())), "{keys}");
    }
}
