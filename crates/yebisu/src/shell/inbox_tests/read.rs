//! herdr-app issue 264: a finished agent is marked read, and unread again,
//! without opening it.
use super::{core::report, *};
use crate::shell::sidebar::tests::agent_menu::{
    H2_ROW, Input, READ, end_herdr2, focused, herdr2, send,
};
use serde_json::json;

#[gpui::test]
fn issue_264_mark_read_and_unread_move_nothing(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "mark-read");
    tick(&view, cx);
    let idle = json!({"app": "claude", "state": "idle", "title": "agent t2"});
    report(&view, cx, idle);
    let front = view.read_with(cx, |this, _| focused(this));
    for expected in ["Idle: agent t2", "Done: agent t2*"] {
        assert_ne!(rows(&view, cx), [expected]);
        send(cx, H2_ROW, Input::Secondary);
        tap(cx, READ);
        assert_eq!(rows(&view, cx), [expected]);
        assert_eq!(view.read_with(cx, |this, _| focused(this)), front);
    }
    assert!(receipts.try_recv().is_err(), "nothing reached a terminal");
    end_herdr2(&view, cx, &root);
}
