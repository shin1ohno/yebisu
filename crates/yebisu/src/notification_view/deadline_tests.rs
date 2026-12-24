//! What runs out by itself is served by the event loop's own timer, each
//! deadline in time although nothing polls and nothing is raised.
use super::*;
use crate::event_loop::{
    FALLBACK,
    tests::{SOON, ago, driven, elapse},
};
use crate::shell::HerdrKind;
use gpui::{Entity, TestAppContext};

const HOST: &str = "deadline@private-peer";

fn live() -> crate::live::Live {
    let mut live = crate::live::Live::default();
    live.connected = true;
    live.apply(sheprd_client::ClientEvent::Snapshot(std::sync::Arc::new(
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("{e}")),
    )));
    live.apply(sheprd_client::ClientEvent::Surface(std::sync::Arc::new(
        crate::mock_peer::surface(7),
    )));
    live
}

/// An event of the connected host that arrived at `received` waits.
fn wait_for_decision(this: &mut Smoke, received: Instant) {
    use sheprd_client::protocol::{SemanticNotification, SemanticNotificationKind};
    this.terminal.reconnect.target = HOST.into();
    let live = live();
    let event = SemanticNotification {
        kind: SemanticNotificationKind::Finished,
        title: "fixture".into(),
        body: None,
        sound: None,
        agent: None,
        workspace_id: None,
        tab_id: None,
        pane_id: None,
        position: None,
    };
    let event = Event::capture(&live, event, received).unwrap_or_else(|e| panic!("{e:?}"));
    let target = event.context(
        HOST.into(),
        HerdrKind::Herdr1,
        this.terminal.link.generation,
    );
    if let Ok(mut inbox) = this.terminal.link.inbox.lock() {
        *inbox = live;
    }
    this.notifications.waiting.push_back((event, target));
}

fn waiting(view: &Entity<Smoke>, cx: &mut TestAppContext) -> usize {
    view.read_with(cx, |this, _| this.notifications.waiting.len())
}

#[gpui::test]
fn an_event_is_decided_when_its_first_second_is_over(cx: &mut TestAppContext) {
    let view = driven(cx);
    view.update(cx, |this, cx| {
        wait_for_decision(this, ago(DECIDE_AFTER - SOON));
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(waiting(&view, cx), 1, "decided before its second was over");
    elapse(cx, SOON * 2);
    assert_eq!(waiting(&view, cx), 0);
    // The default route is Off: decided, not aged out.
    let status = view.read_with(cx, |this, _| this.notifications.status.clone());
    assert!(status.contains("Disabled"), "{status}");
}

#[gpui::test]
fn an_undecidable_event_ages_out(cx: &mut TestAppContext) {
    let view = driven(cx);
    view.update(cx, |this, cx| {
        wait_for_decision(this, ago(notifications::MAX_AGE - SOON));
        // A surface that never comes keeps the target undecided.
        if let Ok(mut inbox) = this.terminal.link.inbox.lock() {
            inbox.surface = None;
        }
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(waiting(&view, cx), 1);
    elapse(cx, SOON * 2);
    assert_eq!(waiting(&view, cx), 0);
    let status = view.read_with(cx, |this, _| this.notifications.status.clone());
    assert!(status.contains("Stale"), "{status}");
}

#[gpui::test]
fn the_toast_and_the_status_line_go_when_their_time_is_over(cx: &mut TestAppContext) {
    let view = driven(cx);
    view.update(cx, |this, cx| {
        this.notifications.toast = Some(Toast {
            tag: "toast".into(),
            title: "Agent finished",
            expires: Instant::now() + SOON,
        });
        cx.notify();
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.notifications.toast.is_some()));
    elapse(cx, SOON * 2);
    assert!(view.read_with(cx, |this, _| this.notifications.toast.is_none()));
    // The status line's own time, set without a frame: it raises.
    view.update(cx, |this, _| {
        this.notifications.set_status("fixture");
        this.notifications.status_until = Some(Instant::now() + SOON);
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.notifications.status_until.is_some()));
    elapse(cx, SOON * 2);
    assert!(view.read_with(cx, |this, _| this.notifications.status_until.is_none()));
}

#[test]
fn quiet_hours_are_due_at_their_first_minute_while_something_is_posted() {
    let now = Instant::now();
    let at = |hour, minute, second| {
        chrono::NaiveTime::from_hms_opt(hour, minute, second).unwrap_or_else(|| panic!("time"))
    };
    let mut state = State::default();
    state.policy.quiet = Some((22 * 60, 7 * 60));
    assert_eq!(state.deadline(now, at(21, 59, 48)), None, "nothing is held");
    state.posted.push_back(Posted {
        tag: "held".into(),
        target: TargetContext {
            host: HOST.into(),
            herdr: HerdrKind::Herdr1,
            generation: 1,
            boot: "boot".into(),
            pane: None,
            tab: None,
            workspace: None,
        },
        received: now,
    });
    let due = |local| state.deadline(now, local).map(|at| at - now);
    assert_eq!(due(at(21, 59, 48)), Some(Duration::from_secs(12)));
    assert_eq!(due(at(22, 0, 1)), Some(Duration::from_secs(24 * 3600 - 1)));
    assert_eq!(due(at(8, 0, 0)), Some(Duration::from_secs(14 * 3600)));
}

#[test]
fn the_earliest_of_several_deadlines_counts() {
    let now = Instant::now();
    let noon = chrono::NaiveTime::from_hms_opt(12, 0, 0).unwrap_or_else(|| panic!("time"));
    let mut state = State::default();
    assert_eq!(
        state.deadline(now, noon),
        None,
        "an idle app needs no timer"
    );
    state.status_until = Some(now + FALLBACK);
    state.toast = Some(Toast {
        tag: "toast".into(),
        title: "Agent finished",
        expires: now + SOON,
    });
    assert_eq!(state.deadline(now, noon), Some(now + SOON));
    state.toast = None;
    assert_eq!(state.deadline(now, noon), Some(now + FALLBACK));
}
