//! Going to an agent or a space by its place (#891, and #53's space keys),
//! with what the peer received.
use super::place;
use crate::{
    app::Smoke,
    palette::tests::support::{Wire, connected},
    shell::close_ask::tests::{bounds, document, draw, list},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::protocol::ClientMessage;
use sheprd_commands::Command;
use std::time::{Duration, Instant};

#[test]
fn issue_891_places_wrap_and_never_pass_the_end() {
    use Command::*;
    for (command, current, count, expected) in [
        (AgentNumber(1), Some(2), 3, Some(0)),
        (AgentNumber(3), None, 3, Some(2)),
        (AgentNumber(4), Some(0), 3, None),
        (NextAgent, Some(2), 3, Some(0)),
        (PreviousAgent, Some(0), 3, Some(2)),
        (NextAgent, None, 3, Some(0)),
        (PreviousAgent, None, 3, Some(2)),
        (NextWorkspace, Some(0), 0, None),
        (PreviousWorkspace, None, 0, None),
        (WorkspaceNumber(0), None, 3, None),
        (Tab, Some(0), 3, None),
    ] {
        assert_eq!(place(command, current, count), expected, "{command:?}");
    }
}

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&Smoke) -> bool,
) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        draw(view, cx);
        if view.read_with(cx, |this, _| ready(this)) {
            return;
        }
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shown(this: &Smoke) -> Option<String> {
    let tab = this.core_tabs().into_iter().find(|tab| tab.active)?;
    tab.panes.get(tab.focused_pane).cloned()
}

fn jump(view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command) -> Option<String> {
    view.update(cx, |this, cx| {
        this.terminal.navigating = None;
        this.jump(command, cx).err().map(|error| error.to_string())
    })
}

/// The focus and space requests Herdr 1 received since the last call.
fn requests(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire) -> Vec<String> {
    for _ in 0..40 {
        draw(view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let Wire::Legacy(wire) = wire else {
        panic!("Herdr 1")
    };
    wire.try_iter()
        .filter_map(|message| match message {
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let value: serde_json::Value =
                    serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                let method = value["method"].as_str()?.to_owned();
                method
                    .ends_with(".focus")
                    .then(|| format!("{method} {}", value["params"]))
            }
            _ => None,
        })
        .collect()
}

/// Three agents on Herdr 2: a number is the row the sidebar draws there.
#[gpui::test]
fn issue_891_a_number_goes_to_the_agent_drawn_there(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    for count in 2..=3 {
        view.update(cx, |this, _| {
            this.run_action(Command::Tab)
                .unwrap_or_else(|e| panic!("new tab: {e}"));
        });
        wait(&view, cx, "a new tab", |this| {
            this.core_tabs().len() == count
        });
    }
    let panes: Vec<String> = view.read_with(cx, |this, _| {
        this.core_tabs()
            .into_iter()
            .flat_map(|tab| tab.panes)
            .collect()
    });
    let states: Vec<_> = panes.iter().map(|pane| (pane.as_str(), "agent")).collect();
    list(&view, cx, &states);
    draw(&view, cx);
    let mut drawn: Vec<_> = panes
        .iter()
        .map(|pane| {
            let row = bounds(cx, &format!("sidebar-core-agent-private-core-{pane}"));
            (
                row.unwrap_or_else(|| panic!("{pane} not drawn")).top(),
                pane.clone(),
            )
        })
        .collect();
    drawn.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let order: Vec<String> = drawn.into_iter().map(|(_, pane)| pane).collect();
    for (number, pane) in [(1, 0), (3, 2), (2, 1)] {
        assert_eq!(jump(&view, cx, Command::AgentNumber(number)), None);
        wait(&view, cx, "the agent", |this| {
            shown(this).as_ref() == Some(&order[pane])
        });
    }
    // Relative to the second, and round the end.
    for pane in [2, 0] {
        assert_eq!(jump(&view, cx, Command::NextAgent), None);
        wait(&view, cx, "the next agent", |this| {
            shown(this).as_ref() == Some(&order[pane])
        });
    }
    let refused = jump(&view, cx, Command::AgentNumber(4)).unwrap_or_default();
    assert!(refused.contains("No agent 4; 3 here"), "{refused}");
    draw(&view, cx);
    assert_eq!(
        view.read_with(cx, |this, _| shown(this)),
        Some(order[0].clone())
    );
}

#[gpui::test]
fn issue_891_a_number_focuses_the_agents_pane_on_herdr1(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    draw(&view, cx);
    let top = |cx: &mut VisualTestContext, pane: &str| {
        bounds(cx, &format!("sidebar-agent-sandbox-{pane}"))
            .unwrap_or_else(|| panic!("{pane} not drawn"))
            .top()
    };
    let second = if top(cx, "w2:p2") > top(cx, "w1:p1") {
        2
    } else {
        1
    };
    requests(&view, cx, &wire);
    assert_eq!(jump(&view, cx, Command::AgentNumber(second)), None);
    assert_eq!(
        requests(&view, cx, &wire),
        [r#"pane.focus {"pane_id":"w2:p2"}"#]
    );
    assert!(jump(&view, cx, Command::AgentNumber(9)).is_some());
    assert_eq!(requests(&view, cx, &wire), [""; 0]);
}

/// The search in the sidebar narrows AGENTS: a number counts what is left.
#[gpui::test]
fn issue_891_a_number_counts_the_rows_the_search_leaves(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    view.update(cx, |this, _| {
        this.run_action(Command::Tab)
            .unwrap_or_else(|e| panic!("new tab: {e}"));
    });
    wait(&view, cx, "a second tab", |this| {
        this.core_tabs().len() == 2
    });
    let panes: Vec<String> = view.read_with(cx, |this, _| {
        this.core_tabs()
            .into_iter()
            .flat_map(|tab| tab.panes)
            .collect()
    });
    let states: Vec<_> = panes.iter().map(|pane| (pane.as_str(), "agent")).collect();
    list(&view, cx, &states);
    // Each in turn is the only row, so one of them is not the first unfiltered.
    for pane in &panes {
        view.update(cx, |this, cx| {
            this.set_sidebar_filter(&format!("agent {pane}"));
            cx.notify();
        });
        draw(&view, cx);
        for other in &panes {
            let row = bounds(cx, &format!("sidebar-core-agent-private-core-{other}"));
            assert_eq!(row.is_some(), other == pane, "{other} with {pane} searched");
        }
        assert_eq!(jump(&view, cx, Command::AgentNumber(1)), None);
        wait(&view, cx, "the agent", |this| {
            shown(this).as_ref() == Some(pane)
        });
        let refused = jump(&view, cx, Command::AgentNumber(2)).unwrap_or_default();
        assert!(refused.contains("No agent 2; 1 here"), "{refused}");
    }
}

/// The space keys of #53's report, on both Herdrs.
#[gpui::test]
fn issue_53_next_space_goes_to_the_space_below(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    requests(&view, cx, &wire);
    assert_eq!(jump(&view, cx, Command::NextWorkspace), None);
    assert_eq!(
        requests(&view, cx, &wire),
        [r#"workspace.focus {"workspace_id":"w2"}"#]
    );

    let (view, cx, _wire, _host) = document(cx);
    let space = |this: &Smoke| {
        let session = crate::actions::current_core_session(&this.terminal)?;
        session.doc?.selected
    };
    wait(&view, cx, "a document space", |this| space(this).is_some());
    let first = view.read_with(cx, |this, _| space(this));
    assert_eq!(jump(&view, cx, Command::NextWorkspace), None);
    wait(&view, cx, "the next space", |this| space(this) != first);
    assert_eq!(jump(&view, cx, Command::PreviousWorkspace), None);
    wait(&view, cx, "back", |this| space(this) == first);
}
