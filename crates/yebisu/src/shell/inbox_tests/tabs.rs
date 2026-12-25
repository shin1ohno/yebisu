//! Several agents of one tab, tab names, and what a close brings to the
//! front (docs/parity/issues.json).
use super::*;
use crate::shell::{
    herdr2_frame::{CoreStatus, session as rows},
    inbox::tabs::{Entry, entries},
    search::tests as peer,
    sidebar::SidebarState,
};
use serde_json::json;
use std::collections::BTreeSet;

const FOLD: &str = "inbox-tab-w1-1";

#[gpui::test]
fn issue_1345_a_tabs_workers_fold_and_the_waiting_one_stands_alone(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let panes = ["w1:p1", "w1:p2", "w1:p3", "w1:p4", "w1:p5"];
    let agents = panes.map(|pane| {
        let waits = pane == "w1:p3";
        let status = if waits {
            AgentStatus::Blocked
        } else {
            AgentStatus::Working
        };
        agent(pane, pane, status, 1)
    });
    says(&view, cx, "a", &agents);
    show_inbox(&view, cx);
    let ids = panes.map(|pane| -> &'static str {
        Box::leak(format!("sidebar-agent-a-{pane}").into_boxed_str())
    });
    let mut all = ids.to_vec();
    all.push(FOLD);
    assert_eq!(painted(cx, &all), [ids[2], FOLD]);
    let count = view.read_with(cx, |this, _| {
        let sections = this.inbox_sections();
        let one = |_: &_| Some(("a".to_owned(), "w1".to_owned(), 1));
        let drawn = entries(&sections, one, &BTreeSet::new());
        drawn
            .iter()
            .flat_map(|(_, entries)| entries)
            .find_map(|entry| match entry {
                Entry::Tab(tab) => Some((tab.working, tab.agents)),
                Entry::Agent(_) => None,
            })
    });
    assert_eq!(count, Some((4, 5)));
    tap(cx, FOLD);
    assert_eq!(
        painted(cx, &all),
        [ids[2], FOLD, ids[0], ids[1], ids[3], ids[4]]
    );
    tap(cx, FOLD);
    assert_eq!(painted(cx, &all), [ids[2], FOLD]);
}

/// A finish in a folded tab comes out of it, with its dot.
#[gpui::test]
fn issue_1345_a_finished_agent_leaves_the_fold(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let four = |last, seq| {
        [
            agent("w1:p1", "1", AgentStatus::Working, 1),
            agent("w1:p2", "2", AgentStatus::Working, 1),
            agent("w1:p3", "3", AgentStatus::Working, 1),
            agent("w1:p4", "4", last, seq),
        ]
    };
    says(&view, cx, "a", &four(AgentStatus::Working, 1));
    show_inbox(&view, cx);
    assert!(cx.debug_bounds("sidebar-agent-a-w1:p4").is_none());
    says(&view, cx, "a", &four(AgentStatus::Done, 2));
    assert!(cx.debug_bounds("sidebar-agent-a-w1:p4-unread").is_some());
}

#[test]
fn issue_2125_the_tabs_own_name_comes_first() {
    use crate::core::{DocCatalog, DocRows, DocSpace, SessionInfo, TabInfo};
    let shown = |auto_name: bool, title: &str| {
        let tab = TabInfo {
            id: "tb1".into(),
            label: "Fix login redirect".into(),
            panes: vec!["t2".into()],
            active: false,
            focused_pane: 0,
            vertical: false,
            auto_name,
            tree: None,
            zoomed: false,
            protected: false,
        };
        let space = DocSpace {
            id: "sp1".into(),
            name: "feat-some-long-branch-name".into(),
            auto_name: false,
            folder: String::new(),
            tree: None,
            tabs: vec![tab],
            busy: Vec::new(),
            pane_names: Default::default(),
        };
        let catalog = [SessionInfo {
            name: "default".into(),
            tabs: Vec::new(),
            confirmed: true,
            core_id: None,
            statuses: Vec::new(),
            created: 0,
            doc: Some(DocCatalog {
                state: DocRows::Readable(vec![space]),
                selected: None,
                local: Vec::new(),
                version: 1,
            }),
        }];
        let status = json!({"app": "claude", "state": "working", "title": title});
        let statuses = [CoreStatus {
            address: "t2".into(),
            status: serde_json::from_value(status).ok(),
        }];
        let state = SidebarState::default();
        let (_, lines) =
            rows::catalog_content("pro-dev", 1, "default", &catalog, &statuses, &state);
        (lines[0].shown.clone(), lines[0].space.clone())
    };
    let space = Some("feat-some-long-branch-name".to_owned());
    assert_eq!(
        shown(false, ""),
        ("Fix login redirect".into(), space.clone())
    );
    assert_eq!(shown(false, "Review").0, "Fix login redirect · Review");
    assert_eq!(shown(true, ""), ("claude".into(), space));
}

/// Closing what was in front brings the next space up; its finished agent
/// was not looked at until the person does something.
#[gpui::test]
fn issue_505_a_close_does_not_read_what_comes_next(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    cx.update(|window, _| window.activate_window());
    let next = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            let snap = this.terminal.live.snapshot.clone();
            let mut snap = (*snap.unwrap_or_else(|| panic!("snapshot"))).clone();
            snap.focused_pane_id = Some("w2:p2".into());
            for agent in &mut snap.agents {
                agent.agent_status = AgentStatus::Done;
            }
            this.terminal.live.snapshot = Some(Arc::new(snap));
            this.shell.inbox.note_window(true);
            this.note_inbox_update();
            this.poll_inbox(cx);
        });
        cx.run_until_parked();
        let id = id("A", HerdrKind::Herdr1, "w2:p2");
        view.read_with(cx, |this, _| this.unread_agents().contains(&id))
    };
    view.update(cx, |this, _| {
        this.run_action(sheprd_commands::Command::ClosePane)
            .unwrap_or_else(|error| panic!("{error}"));
        this.terminal.navigating = None;
    });
    assert!(next(&view, cx), "nobody looked at it yet");
    tap(cx, "sidebar-agent-A-w2:p2");
    assert!(!next(&view, cx), "the person did");
}

/// The numbers count the rows; a step also visits the agents a tab folded.
#[gpui::test]
fn the_steps_visit_the_folded_agents(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    says(
        &view,
        cx,
        "a",
        &[
            agent("w1:p1", "One", AgentStatus::Blocked, 1),
            agent("w1:p2", "Two", AgentStatus::Working, 2),
            agent("w1:p3", "Three", AgentStatus::Working, 3),
            agent("w1:p4", "Four", AgentStatus::Working, 4),
        ],
    );
    view.update(cx, |this, _| {
        this.shell.sidebar.view = SidebarView::Inbox;
        let agents = this.sidebar_rows("").agents;
        assert_eq!(this.inbox_order(&agents, false).len(), 1);
        assert_eq!(this.inbox_order(&agents, true).len(), 4);
    });
}
