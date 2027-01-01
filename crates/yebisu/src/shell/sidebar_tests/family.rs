//! Helper agents drawn under the agent that started them, with real touches
//! on the painted rows of a Herdr 2 host.
use super::agent_menu::{end_herdr2, focused, herdr2, middle, settle, wait_for};
use crate::{
    app::Smoke,
    core::kin::{Fact, Facts},
    shell::{herdr2_frame::CoreStatus, sidebar_status::SidebarStatus},
};
use gpui::{Entity, TestAppContext, TouchEvent, TouchPhase, VisualTestContext};
use serde_json::json;

const PARENT: &str = r"sidebar-core-agent-pro-dev-yebisu\u{0}t1";
const HELPER: &str = r"sidebar-core-agent-pro-dev-yebisu\u{0}t2";
const PARENT_NAME: &str = r"sidebar-core-agent-pro-dev-yebisu\u{0}t1-name";
const HELPER_NAME: &str = r"sidebar-core-agent-pro-dev-yebisu\u{0}t2-name";
const FOLD: &str = r"sidebar-fold-pro-dev-yebisu\u{0}t1";

/// One finger down and up at the middle of `selector`.
fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = middle(cx, selector);
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: gpui::TouchId(7),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

fn publish(view: &Entity<Smoke>, cx: &mut VisualTestContext, states: [(&str, &str); 2]) {
    view.update(cx, |this, cx| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        let mailbox = core.statuses_mailbox();
        mailbox.publish(
            states
                .into_iter()
                .map(|(address, state)| CoreStatus {
                    address: address.into(),
                    status: serde_json::from_value(json!({
                        "app": "claude", "state": state, "title": format!("agent {address}"),
                    }))
                    .unwrap_or_else(|e| panic!("status: {e}")),
                })
                .collect(),
        );
        let helper = Fact {
            parent: Some("t1".into()),
            ..Fact::default()
        };
        mailbox.publish_facts(Facts::from([
            ("t1".to_owned(), Fact::default()),
            ("t2".to_owned(), helper),
        ]));
        cx.notify();
    });
    settle(view, cx);
}

/// herdr-app #819: a helper that is done says so, in its own row and under the
/// agent that started it, whatever that one does.
#[gpui::test]
fn issue_819_a_finished_helper_says_done_under_its_working_agent(cx: &mut TestAppContext) {
    use crate::shell::{
        herdr2_frame::sidebar::herdr2_hosts,
        sidebar::{family_rows::families, model::agents_list},
        sidebar_status::SidebarStatus::{Done, Working},
    };
    let (view, _receipts, root, cx) = herdr2(cx, "family-done");
    publish(&view, cx, [("t1", "working"), ("t2", "done")]);
    assert!(cx.debug_bounds(HELPER).is_some(), "its row is drawn");
    view.read_with(cx, |this, _| {
        let state = &this.shell.sidebar;
        let hosts = herdr2_hosts(state, &this.terminal, &this.board.hidden_core);
        let rows = families(&hosts, agents_list(&hosts), "", state);
        let shown = rows
            .iter()
            .map(|row| {
                let status = row.line.row.status;
                (
                    row.line.row.name.as_str(),
                    row.depth,
                    status,
                    status.label(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            shown,
            [
                ("agent t1", 0, Working, "Working"),
                ("agent t2", 1, Done, "Done")
            ]
        );
        assert_eq!(rows[0].helper_status, Some(Done), "the folded parent's dot");
        // What its own tab's row and the search read.
        let own = hosts.iter().flat_map(|host| &host.terminals);
        let own = own
            .filter(|terminal| terminal.parent.is_some())
            .map(|terminal| terminal.status)
            .collect::<Vec<_>>();
        assert_eq!(own, [Done]);
    });
    end_herdr2(&view, cx, &root);
}

#[gpui::test]
fn a_helper_is_drawn_under_its_agent_and_folds_away(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "family");
    publish(&view, cx, [("t1", "working"), ("t2", "blocked")]);
    let bounds = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is not painted"))
    };
    let (parent, helper) = (bounds(cx, PARENT), bounds(cx, HELPER));
    assert_eq!(helper.top(), parent.bottom(), "right below its parent");
    assert_eq!(f32::from(helper.left() - parent.left()), 16.);
    assert!(f32::from(helper.size.height) >= 44.);
    let (parent, helper) = (bounds(cx, PARENT_NAME), bounds(cx, HELPER_NAME));
    assert_eq!(f32::from(helper.left() - parent.left()), 16.);
    let fold = bounds(cx, FOLD).size;
    assert!(f32::from(fold.width) >= 44. && f32::from(fold.height) >= 44.);

    let before = view.read_with(cx, |this, _| focused(this));
    tap(cx, FOLD);
    settle(&view, cx);
    assert!(cx.debug_bounds(HELPER).is_none(), "folded away");
    assert!(cx.debug_bounds(PARENT).is_some());
    assert_eq!(
        view.read_with(cx, |this, _| focused(this)),
        before,
        "the fold button opens nothing"
    );
    tap(cx, FOLD);
    settle(&view, cx);
    assert!(cx.debug_bounds(HELPER).is_some(), "shown again");

    // It is in no tab: a tap looks at it, and only the button opens it.
    tap(cx, HELPER);
    settle(&view, cx);
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    assert_eq!(view.read_with(cx, |this, _| focused(this)), before);
    tap(cx, "pane-map-open-tab");
    wait_for(&view, cx, "the helper opened", |this| {
        focused(this).as_deref() == Some("t2")
    });
    end_herdr2(&view, cx, &root);
}

/// What a host lists, up to the rows: a helper in a tab of its own and one on
/// an added machine stand under the agent that started them, each with its
/// own status, and a tap on the helper goes to its tab.
#[gpui::test]
fn issue_1188_helpers_a_host_lists_stand_under_their_parent(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "issue-1188");
    for address in ["t2", "t1"] {
        view.update(cx, |this, _| {
            this.try_core_command(crate::core::Command::FocusAddress(address.into()))
                .unwrap_or_else(|e| panic!("{e}"));
        });
        wait_for(&view, cx, "a tab of its own", |this| {
            focused(this).as_deref() == Some(address)
        });
    }
    let listed = [
        ("t1", None, "working"),
        ("t2", Some("t1"), "done"),
        ("box/t7", Some("t1"), "blocked"),
    ]
    .map(|(address, parent, state)| {
        serde_json::from_value(json!({
            "address": address, "state": "live", "parent": parent,
            "status": {"app": "claude", "state": state, "title": address},
        }))
        .unwrap_or_else(|e| panic!("terminal: {e}"))
    });
    view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("core"));
        core.statuses_mailbox().publish_list(&listed);
        let rows = this.sidebar_rows("").families;
        let mut drawn: Vec<_> = rows
            .iter()
            .map(|row| {
                let pane = row.line.row.identity.pane.rsplit('\0').next();
                (pane.unwrap_or_default(), row.depth, row.line.row.status)
            })
            .collect();
        assert_eq!(drawn.remove(0), ("t1", 0, SidebarStatus::Working));
        drawn.sort_unstable_by_key(|(pane, ..)| *pane);
        assert_eq!(
            drawn,
            [
                ("box/t7", 1, SidebarStatus::NeedsYou),
                ("t2", 1, SidebarStatus::Done),
            ]
        );
    });
    settle(&view, cx);
    tap(cx, HELPER);
    wait_for(&view, cx, "the helper's tab", |this| {
        focused(this).as_deref() == Some("t2")
    });
    end_herdr2(&view, cx, &root);
}
