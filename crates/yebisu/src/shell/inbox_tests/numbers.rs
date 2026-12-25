//! The numbers Option shows (#890) and the agents Option-Command-1 to 9 go to
//! (#891) follow the rows as drawn, in the Hosts view and in the Inbox.
use super::{agent, says, show_inbox, window};
use crate::{settings::agent_groups::AgentGroups, shell::close_ask::tests::bounds};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use sheprd_client::protocol::AgentStatus::{Blocked, Idle, Working};
use std::time::Duration;

const ROWS: [(&str, &str); 4] = [("one", "p1"), ("one", "p2"), ("two", "p1"), ("two", "p2")];

/// The agents' hosts and panes from top to bottom, after checking that the
/// Nth of them shows N.
fn numbered(cx: &mut VisualTestContext, view: &str) -> Vec<(&'static str, &'static str)> {
    cx.simulate_modifiers_change(Modifiers::alt());
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    let mut rows: Vec<_> = ROWS
        .into_iter()
        .map(|(host, pane)| {
            let row = bounds(cx, &format!("sidebar-agent-{host}-{pane}"));
            (
                row.unwrap_or_else(|| panic!("{view}: {host} {pane}")),
                (host, pane),
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        a.0.top()
            .partial_cmp(&b.0.top())
            .unwrap_or_else(|| panic!("NaN"))
    });
    for (index, (row, at)) in rows.iter().enumerate() {
        let number = bounds(cx, &format!("agent-number-{}", index + 1))
            .unwrap_or_else(|| panic!("{view}: no number {}", index + 1));
        assert!(row.contains(&number.center()), "{view}: {at:?}");
    }
    assert!(bounds(cx, "agent-number-5").is_none(), "{view}");
    cx.simulate_modifiers_change(Modifiers::none());
    cx.run_until_parked();
    rows.into_iter().map(|(_, at)| at).collect()
}

#[gpui::test]
fn issue_891_numbers_follow_the_rows_as_drawn(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    cx.update(|window, cx| {
        window.activate_window();
        let focus = view.read(cx).terminal_focus.clone();
        focus.focus(window, cx);
    });
    says(
        &view,
        cx,
        "one",
        &[agent("p1", "a", Idle, 1), agent("p2", "b", Working, 2)],
    );
    says(
        &view,
        cx,
        "two",
        &[agent("p1", "c", Working, 3), agent("p2", "d", Blocked, 4)],
    );
    let mut orders = Vec::new();
    for by in [AgentGroups::None, AgentGroups::Machine] {
        view.update(cx, |this, cx| {
            this.shell.sidebar.agent_groups = by;
            cx.notify();
        });
        cx.run_until_parked();
        orders.push(numbered(cx, &format!("{by:?}")));
    }
    show_inbox(&view, cx);
    orders.push(numbered(cx, "Inbox"));
    assert_ne!(orders[1], orders[2], "the views list alike: a weak fixture");
    // The key goes where the number is.
    for (index, (host, _)) in orders[2].iter().enumerate() {
        cx.simulate_keystrokes(&format!("alt-cmd-{}", index + 1));
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(this.terminal.reconnect.target, *host, "place {}", index + 1);
        });
    }
}
