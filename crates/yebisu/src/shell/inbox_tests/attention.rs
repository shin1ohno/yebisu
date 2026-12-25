//! Who is told of: a helper that waits, an agent that rings, and which one it
//! is (herdr-app issues 1789, 1780 and 1772).
use super::*;
use crate::{
    notifications::{Policy, Route},
    shell::pane_map::sheet::Shown,
    shell::sidebar::tests::agent_menu::{end_herdr2, focused, herdr2, wait_for},
};
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;

const FIRST: &str = "inbox-banner-0";

fn toast(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        this.notifications.policy = Policy {
            route: Route::Toast,
            ..Policy::default()
        };
    });
}

/// The core lists `list`, as its poll keeps it.
fn lists(view: &Entity<Smoke>, cx: &mut VisualTestContext, list: Value) {
    let list: Vec<Terminal> =
        serde_json::from_value(list).unwrap_or_else(|error| panic!("terminals: {error}"));
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
        let statuses = mailbox.note_now(&list);
        mailbox.publish(statuses);
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    cx.run_until_parked();
}

fn working(state: &str, parent: Value) -> Value {
    json!([{"address": "t2", "state": "live", "parent": parent,
            "status": {"state": state, "app": "claude", "title": "child"}}])
}

#[gpui::test]
fn issue_1789_a_helper_alerts_when_it_waits_and_not_when_it_is_done(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "helper-alert");
    toast(&view, cx);
    let banners = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        let drawn = cx.debug_bounds(FIRST).is_some();
        assert_eq!(view.read_with(cx, |this, _| this.has_banners()), drawn);
        drawn
    };
    lists(&view, cx, working("working", json!("t1")));
    lists(&view, cx, working("done", json!("t1")));
    assert!(!banners(&view, cx), "its parent hears of that");
    lists(&view, cx, working("working", json!("t1")));
    lists(&view, cx, working("blocked", json!("t1")));
    assert!(banners(&view, cx));
    tap(cx, FIRST);
    // It is in no tab: the tap looks at it, as one on its row does.
    wait_for(&view, cx, "the tap looks at the helper", |this| {
        this.pane_map_open()
    });
    let shown = view.read_with(cx, |this, _| {
        let open = this.shell.pane_map.open.as_ref();
        open.map(|open| open.shown.clone())
    });
    assert_eq!(shown, Some(Shown::Peek("t2".into())));
    end_herdr2(&view, cx, &root);
}

/// The same finish of an agent nobody started is told.
#[gpui::test]
fn issue_1789_an_agent_of_its_own_still_tells_that_it_is_done(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "own-alert");
    toast(&view, cx);
    lists(&view, cx, working("working", Value::Null));
    lists(&view, cx, working("done", Value::Null));
    assert!(cx.debug_bounds(FIRST).is_some());
    end_herdr2(&view, cx, &root);
}

#[gpui::test]
fn issue_1780_a_bell_of_a_working_agent_asks_for_the_person(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "bell");
    lists(&view, cx, working("working", Value::Null));
    let ring = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            let core = this.terminal.core.as_ref();
            core.unwrap_or_else(|| panic!("core")).ring_for_test("t2");
            this.poll_inbox(cx);
        });
        cx.run_until_parked();
        let shown = cx.debug_bounds(FIRST).is_some();
        let second = cx.debug_bounds("inbox-banner-1").is_some();
        (shown, second)
    };
    let muted = Policy {
        route: Route::Toast,
        muted: true,
        ..Policy::default()
    };
    view.update(cx, |this, _| this.notifications.policy = muted);
    assert_eq!(ring(&view, cx), (false, false), "Mute holds");
    toast(&view, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(6));
    assert_eq!(ring(&view, cx), (true, false));
    assert_eq!(ring(&view, cx), (true, false), "one banner for both");
    assert_eq!(rows(&view, cx), ["Working: child"], "its state stays");
    assert_eq!(
        view.read_with(cx, |this, _| focused(this)).as_deref(),
        Some("t1")
    );
    end_herdr2(&view, cx, &root);
}

/// Rings the bell of `t2`; whether a banner is drawn at the same tick.
fn rings(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("core")).ring_for_test("t2");
        this.poll_inbox(cx);
    });
    cx.run_until_parked();
    cx.debug_bounds(FIRST).is_some()
}

/// Mute Alerts holds for a bell; the delay of "Needs you" does not, because
/// no later look can tell whether a bell still waits.
#[gpui::test]
fn issue_1780_a_muted_agents_bell_is_silent_and_a_delay_holds_no_bell(cx: &mut TestAppContext) {
    use crate::shell::sidebar::tests::agent_menu::{H2_ROW, Input, send};
    let (view, _receipts, root, cx) = herdr2(cx, "bell-mute");
    toast(&view, cx);
    view.update(cx, |this, _| this.notifications.policy.blocked_delay = 30);
    lists(&view, cx, working("working", Value::Null));
    let toggle = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        send(cx, H2_ROW, Input::Secondary);
        tap(cx, "sidebar-agent-mute");
        tick(view, cx);
    };
    toggle(&view, cx);
    assert!(!rings(&view, cx), "muted");
    toggle(&view, cx);
    let later = std::time::Duration::from_secs(6);
    cx.executor().advance_clock(later);
    assert!(rings(&view, cx), "told at once");
    end_herdr2(&view, cx, &root);
}

#[gpui::test]
fn issue_1772_the_banner_names_the_agent_and_not_the_tab_number(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    toast(&view, cx);
    let title = "Fix the login redirect";
    for (status, seq) in [(AgentStatus::Working, 1), (AgentStatus::Done, 2)] {
        says(&view, cx, "a", &[agent("w1:p1", title, status, seq)]);
    }
    assert!(cx.debug_bounds(FIRST).is_some());
    let told = view.read_with(cx, |this, _| this.banner_texts());
    assert_eq!(told, [(title.to_owned(), "repo · a".to_owned())]);
}
