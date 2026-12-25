//! Herdr 2: changes are seen when they arrive, session by session.
use super::*;
use crate::shell::{
    herdr2_frame::CoreStatus,
    sidebar::tests::agent_menu::{H2_ROW, end_herdr2, herdr2},
};
use serde_json::json;

pub(super) fn report(view: &Entity<Smoke>, cx: &mut VisualTestContext, status: serde_json::Value) {
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("a Herdr 2 session"));
        core.statuses_mailbox().publish(vec![CoreStatus {
            address: "t2".into(),
            status: Some(serde_json::from_value(status).unwrap_or_else(|e| panic!("{e}"))),
        }]);
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    cx.run_until_parked();
}

/// F02: Working to Done of an agent nobody watches is unread although the
/// sidebar is collapsed and drew nothing in between.
#[gpui::test]
fn a_herdr2_finish_is_seen_while_the_sidebar_is_hidden(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-finish");
    tick(&view, cx);
    assert_eq!(rows(&view, cx), ["Working: agent t2"]);
    view.update(cx, |this, cx| {
        this.actions.board_hidden = true;
        this.shell.inbox.note_window(false);
        cx.notify();
    });
    report(
        &view,
        cx,
        json!({"app": "claude", "state": "done", "title": "agent t2"}),
    );
    assert_eq!(rows(&view, cx), ["Done: agent t2*"]);
    end_herdr2(&view, cx, &root);
}

/// F01: what a blocked agent waits for, and a working one's progress, are
/// host text on one line.
#[gpui::test]
fn a_herdr2_row_says_what_the_agent_waits_for(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-detail");
    let detail = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let sections = this.inbox_sections();
            let row = sections.first().and_then(|(_, rows)| rows.first().cloned());
            row.map(|row| (row.detail, row.progress))
        })
    };
    report(
        &view,
        cx,
        json!({"app": "claude", "state": "blocked", "kind": "permission", "title": "x"}),
    );
    assert_eq!(
        detail(&view, cx),
        Some((Some("Asks for permission".into()), None))
    );
    report(
        &view,
        cx,
        json!({"app": "claude", "state": "working", "msg": "step\n2", "progress": 40, "title": "x"}),
    );
    assert_eq!(detail(&view, cx), Some((Some("step 2".into()), Some(40))));
    show_inbox(&view, cx);
    assert!(cx.debug_bounds(H2_ROW).is_some(), "drawn in the Inbox");
    end_herdr2(&view, cx, &root);
}
