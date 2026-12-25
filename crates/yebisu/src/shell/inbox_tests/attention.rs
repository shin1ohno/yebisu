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

/// The agent `t2`; the `parent` that started it runs an agent too.
fn working(state: &str, parent: Value) -> Value {
    let mut list = vec![json!({"address": "t2", "state": "live", "parent": parent,
            "status": {"state": state, "app": "claude", "title": "child"}})];
    if let Some(parent) = parent.as_str() {
        let status = json!({"state": "working", "app": "claude", "title": "parent"});
        list.push(json!({"address": parent, "state": "live", "status": status}));
    }
    json!(list)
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

/// Its parent has ended, so nobody else hears that the helper finished.
#[gpui::test]
fn a_helper_whose_parent_ended_tells_the_person(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "orphan-alert");
    toast(&view, cx);
    let helper = |state: &str| working(state, json!("t9"))[0].clone();
    let parent = json!({"address": "t9", "state": "live", "argv": ["claude"],
        "status": {"state": "idle", "app": "claude", "title": "parent"}});
    lists(&view, cx, json!([parent, helper("working")]));
    lists(&view, cx, json!([parent, helper("done")]));
    let told = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        let names = view.read_with(cx, |this, _| this.shell.inbox.banners.names());
        names.contains(&"child".to_owned())
    };
    assert!(!told(&view, cx), "its parent hears of that");
    lists(&view, cx, json!([parent, helper("working")]));
    lists(&view, cx, json!([helper("working")]));
    lists(&view, cx, json!([helper("done")]));
    assert!(told(&view, cx));
    end_herdr2(&view, cx, &root);
}

/// A bell asks for the person only while the agent works, and not when it is
/// in front of them.
#[gpui::test]
fn a_bell_of_a_resting_or_a_watched_agent_is_silent(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "bell-rest");
    toast(&view, cx);
    for state in ["idle", "other"] {
        lists(&view, cx, working(state, Value::Null));
        assert!(!rings(&view, cx), "{state}");
    }
    lists(&view, cx, working("working", Value::Null));
    let front = [crate::shell::inbox::feed::core_key(
        "pro-dev", "yebisu", "t2",
    )]
    .into();
    let ring = |view: &Entity<Smoke>, cx: &mut VisualTestContext, viewed| {
        view.update(cx, |this, cx| {
            let core = this.terminal.core.as_ref();
            core.unwrap_or_else(|| panic!("core")).ring_for_test("t2");
            this.poll_bells(60_000, viewed, cx);
            this.shell.inbox.banners.names()
        })
    };
    let before = ring(&view, cx, &front);
    assert!(before.is_empty(), "{before:?}");
    assert_eq!(ring(&view, cx, &Default::default()), ["child"]);
    end_herdr2(&view, cx, &root);
}

/// One alert for a burst of bells, then one a minute at most, until the
/// person opens the agent: the next bell after that is told at once.
#[gpui::test]
fn issue_1780_a_ringing_agent_alerts_once_a_minute_until_it_is_opened(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "bell-minute");
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::System
    });
    lists(&view, cx, working("working", Value::Null));
    let key = crate::shell::inbox::feed::core_key("pro-dev", "yebisu", "t2");
    // At second `at` a bell rings; whether that alerted.
    let ring = |view: &Entity<Smoke>, cx: &mut VisualTestContext, at: u64, front: bool| {
        view.update(cx, |this, cx| {
            let before = this.shell.inbox.banners.posted_to();
            let core = this.terminal.core.as_ref();
            core.unwrap_or_else(|| panic!("core")).ring_for_test("t2");
            let viewed = front.then(|| key.clone()).into_iter().collect();
            this.poll_bells(at * 1_000, &viewed, cx);
            this.shell.inbox.banners.posted_to() != before
        })
    };
    let told = |view: &Entity<Smoke>, cx: &mut VisualTestContext, seconds: &[u64]| {
        let told = seconds.iter().map(|at| ring(view, cx, *at, false));
        told.collect::<Vec<_>>()
    };
    let bells = [
        1_000, 1_001, 1_006, 1_030, 1_059, 1_060, 1_061, 1_119, 1_120,
    ];
    let alerts = [true, false, false, false, false, true, false, false, true];
    assert_eq!(told(&view, cx, &bells), alerts);
    assert!(!ring(&view, cx, 1_130, true), "it is in front");
    assert_eq!(told(&view, cx, &[1_131, 1_140]), [true, false]);
    end_herdr2(&view, cx, &root);
}

/// After the core started again `t2` is another agent, which has not rung yet;
/// a deleted host leaves nothing behind.
#[gpui::test]
fn a_restarted_cores_agent_does_not_inherit_the_quiet_minute(cx: &mut TestAppContext) {
    use yebisu_parity::inbox::{Batch, Herdr, Report, Word};
    let (view, _receipts, root, cx) = herdr2(cx, "bell-core");
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::System
    });
    lists(&view, cx, working("working", Value::Null));
    let told = view.update(cx, |this, cx| {
        [None, Some("another core"), None, Some("")].map(|core| {
            let key = crate::shell::inbox::feed::core_key("pro-dev", "yebisu", "t2");
            if core == Some("") {
                // The host is deleted, and added again.
                this.forget_banners("pro-dev");
            } else if let Some(core) = core {
                let batch = Batch {
                    host: key.host.clone(),
                    herdr: Herdr::Two,
                    epoch: core.to_owned(),
                    now_ms: 1_000,
                    complete: true,
                    reports: vec![Report::new(key, Word::Working)],
                };
                this.shell.inbox.model.observe(batch, &Default::default());
                this.redraw_inbox(cx);
            }
            let before = this.shell.inbox.banners.posted_to();
            let session = this.terminal.core.as_ref();
            (session.unwrap_or_else(|| panic!("core"))).ring_for_test("t2");
            this.poll_bells(1_000, &Default::default(), cx);
            this.shell.inbox.banners.posted_to() != before
        })
    });
    assert_eq!(told, [true, true, false, true]);
    end_herdr2(&view, cx, &root);
}

/// With System, a bell that rings on posts one notification, not one a bell.
#[gpui::test]
fn a_bell_that_rings_on_posts_once_a_minute(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "bell-posts");
    lists(&view, cx, working("idle", Value::Null));
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::System
    });
    let posted = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        rings(view, cx);
        view.read_with(cx, |this, _| this.shell.inbox.banners.posted_to())
    };
    assert_eq!(posted(&view, cx), None, "it does not work");
    lists(&view, cx, working("working", Value::Null));
    let first = posted(&view, cx);
    assert!(first.is_some());
    assert_eq!(posted(&view, cx), first);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(61));
    assert_ne!(posted(&view, cx), first);
    // More than the 64 that a tap can open: the system forgets the oldest.
    for _ in 0..70 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(61));
        posted(&view, cx);
    }
    view.update(cx, |this, cx| {
        assert_eq!(
            this.notifications.withdrawn.first(),
            first.map(|(tag, _)| tag).as_ref()
        );
        this.notifications.withdrawn.clear();
        this.forget_inbox_host("pro-dev", cx);
        assert_eq!(this.notifications.withdrawn.len(), 64, "a deleted host's");
    });
    end_herdr2(&view, cx, &root);
}

/// An agent whose turn is over while a shell it left still runs is news once,
/// is not among the working ones, and is not news again when the shell ends.
#[gpui::test]
fn an_agent_that_left_a_shell_running_has_finished_once(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "background");
    toast(&view, cx);
    let says = |state: &str, message: &str| {
        let mut list = working(state, Value::Null);
        list[0]["status"]["msg"] = json!(message);
        list
    };
    lists(&view, cx, says("working", ""));
    let later = std::time::Duration::from_secs(5);
    cx.executor().advance_clock(later);
    lists(&view, cx, says("working", "1 shell still running"));
    assert_eq!(rows(&view, cx), ["Done: child*"]);
    assert!(cx.debug_bounds(FIRST).is_some());
    view.update(cx, |this, _| {
        this.notifications.policy.badge = true;
        this.notifications
            .badge
            .record(|count| assert_eq!(count, 1));
        this.poll_badge();
    });
    cx.executor().advance_clock(later * 2);
    tick(&view, cx);
    assert!(cx.debug_bounds(FIRST).is_none());
    lists(&view, cx, says("idle", ""));
    assert_eq!(rows(&view, cx), ["Done: child*"]);
    assert!(cx.debug_bounds(FIRST).is_none(), "told once");
    end_herdr2(&view, cx, &root);
}
