//! F05: a banner for an agent that needs the person or has finished.
use super::{core::report, *};
use crate::{
    notifications::{Policy, Route},
    shell::{
        search::tests as peer,
        sidebar::tests::agent_menu::{end_herdr2, focused, herdr2, wait_for},
    },
};
use serde_json::json;

const FIRST: &str = "inbox-banner-0";

fn told(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    let drawn = [
        "inbox-banner-0",
        "inbox-banner-1",
        "inbox-banner-2",
        "inbox-banner-3",
    ];
    let drawn = painted(cx, &drawn).len();
    assert_eq!(drawn > 0, view.read_with(cx, |this, _| this.has_banners()));
    drawn
}

/// Settings › Notifications › Delivery: Toast. The default is Off.
fn toast(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| this.notifications.policy = policy());
}

fn policy() -> Policy {
    Policy {
        route: Route::Toast,
        ..Policy::default()
    }
}

fn working(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str) {
    says(
        view,
        cx,
        host,
        &[agent("w1:p1", "One", AgentStatus::Working, 1)],
    );
}

/// Needs you and Done on a hidden host show one banner each, once: the same
/// list again shows none, and it goes after five seconds.
#[gpui::test]
fn a_hidden_hosts_news_shows_once_and_goes(cx: &mut TestAppContext) {
    for status in [AgentStatus::Blocked, AgentStatus::Done] {
        let (view, cx) = window(cx, 1200.);
        toast(&view, cx);
        working(&view, cx, "a");
        assert_eq!(told(&view, cx), 0, "a first list is not news");
        says(&view, cx, "a", &[agent("w1:p1", "One", status, 2)]);
        assert_eq!(told(&view, cx), 1, "{status:?}");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(5_100));
        tick(&view, cx);
        assert_eq!(told(&view, cx), 0, "its time is over");
        says(&view, cx, "a", &[agent("w1:p1", "One", status, 2)]);
        assert_eq!(told(&view, cx), 0, "the same turn again");
    }
}

/// Mute, quiet hours and Delivery: Off are kept; three banners at most.
#[gpui::test]
fn the_notification_settings_hold_for_banners(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    toast(&view, cx);
    let policies: [fn(&mut Policy); 3] = [
        |policy| policy.muted = true,
        |policy| policy.quiet = Some((0, 1440)),
        |policy| policy.route = Route::Off,
    ];
    for (turn, change) in (1..).zip(policies) {
        view.update(cx, |this, _| {
            this.notifications.policy = policy();
            change(&mut this.notifications.policy);
        });
        says(
            &view,
            cx,
            "a",
            &[agent("w1:p1", "One", AgentStatus::Working, 2 * turn)],
        );
        says(
            &view,
            cx,
            "a",
            &[agent("w1:p1", "One", AgentStatus::Blocked, 2 * turn + 1)],
        );
        assert_eq!(told(&view, cx), 0, "{turn}");
    }
    view.update(cx, |this, _| this.notifications.policy = policy());
    let many = |status, seq| {
        ["w1:p1", "w1:p2", "w1:p3", "w1:p4"].map(|pane| agent(pane, pane, status, seq))
    };
    says(&view, cx, "a", &many(AgentStatus::Working, 20));
    says(&view, cx, "a", &many(AgentStatus::Done, 21));
    assert_eq!(told(&view, cx), 3);
}

/// Another client looked, or the agent works again: its banner is no news.
#[gpui::test]
fn a_banner_goes_with_its_news(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    toast(&view, cx);
    working(&view, cx, "a");
    says(
        &view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 2)],
    );
    assert_eq!(told(&view, cx), 1);
    says(
        &view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Idle, 2)],
    );
    assert_eq!(told(&view, cx), 0);
}

/// A tap opens the agent on its hidden host, with one request.
#[gpui::test]
fn a_tap_on_a_banner_opens_the_agent(cx: &mut TestAppContext) {
    let (view, hidden, cx) = peer::terminal(cx);
    toast(&view, cx);
    let shown = peer::connect(&view, cx, "B");
    tick(&view, cx);
    let state = |view: &Entity<Smoke>, cx: &mut VisualTestContext, status, seq| {
        view.update(cx, |this, cx| {
            let live = this
                .board
                .hidden
                .get_mut("A")
                .map(|terminal| &mut terminal.live);
            let live = live.unwrap_or_else(|| panic!("A is hidden"));
            let snap = live.snapshot.clone().unwrap_or_else(|| panic!("snapshot"));
            let mut snap = (*snap).clone();
            snap.agents[0].agent_status = status;
            snap.agents[0].state_change_seq = seq;
            live.snapshot = Some(Arc::new(snap));
            this.note_inbox_update();
            this.poll_inbox(cx);
        });
    };
    state(&view, cx, AgentStatus::Working, 50);
    state(&view, cx, AgentStatus::Done, 51);
    assert_eq!(told(&view, cx), 1);
    peer::requests(&hidden);
    peer::requests(&shown);
    tap(cx, FIRST);
    let requests = peer::requests(&hidden);
    assert_eq!(
        requests.iter().filter(|r| r.contains("w1:p1")).count(),
        1,
        "{requests:?}"
    );
    assert!(peer::requests(&shown).is_empty());
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, "A");
        assert!(!this.has_banners());
    });
}

/// Herdr 1 sends its own event for the same finish: one banner, not two; an
/// event of a pane that is no agent still shows the plain toast.
#[gpui::test]
fn herdr1s_own_event_adds_no_second_toast(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    toast(&view, cx);
    tick(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(this.inbox_tells_of("A", "w1:p1"));
        assert!(!this.inbox_tells_of("A", "w9:p9"));
        assert!(!this.inbox_tells_of("B", "w1:p1"));
    });
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::System
    });
    view.read_with(cx, |this, _| assert!(!this.inbox_tells_of("A", "w1:p1")));
}

/// Herdr 2: news of an agent in another tab shows a banner and a tap goes to
/// it; the same news of the agent in front shows none.
#[gpui::test]
fn herdr2_news_shows_and_opens_unless_it_is_in_front(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-banner");
    toast(&view, cx);
    let state = |view: &Entity<Smoke>, cx: &mut VisualTestContext, state: &str| {
        report(
            view,
            cx,
            json!({"app": "claude", "state": state, "title": "agent t2"}),
        );
    };
    state(&view, cx, "working");
    state(&view, cx, "blocked");
    assert_eq!(told(&view, cx), 1);
    tap(cx, FIRST);
    wait_for(&view, cx, "t2 in front", |this| {
        focused(this).as_deref() == Some("t2")
    });
    view.update(cx, |this, _| this.shell.inbox.note_window(true));
    state(&view, cx, "working");
    view.update(cx, |this, _| this.shell.inbox.note_window(true));
    state(&view, cx, "done");
    let (told, rows) = (told(&view, cx), rows(&view, cx));
    end_herdr2(&view, cx, &root);
    assert_eq!((told, rows), (0, vec!["Idle: agent t2".to_owned()]));
}
