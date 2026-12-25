//! Attacks on a finish that is taken back: joined ones, one kept for a lost
//! link, and what is left behind.
use super::tests::{current_target, ready_live, semantic};
use super::*;
use gpui::{AppContext, TestAppContext};
use sheprd_client::protocol::ClientShellSnapshot;
use std::sync::Arc;

const OTHER: &str = "w9:p9";

/// Changes the snapshot that the reader holds.
fn edit(this: &Smoke, change: impl FnOnce(&mut ClientShellSnapshot)) {
    let inbox = &this.terminal.link.inbox;
    let mut live = inbox.lock().unwrap_or_else(|e| e.into_inner());
    let mut snapshot = live.snapshot.as_deref().cloned();
    change(snapshot.as_mut().unwrap_or_else(|| panic!("a snapshot")));
    live.snapshot = snapshot.map(Arc::new);
}

fn say(this: &Smoke, pane: Option<&str>, status: AgentStatus) {
    edit(this, |snapshot| {
        for agent in &mut snapshot.agents {
            if Some(&*agent.pane_id) == pane {
                agent.agent_status = status;
            }
        }
    });
}

/// `target`'s agent finished two seconds ago.
fn finish(this: &mut Smoke, target: &TargetContext, cx: &mut Context<Smoke>) {
    let live = ready_live();
    let received = Instant::now() - Duration::from_secs(2);
    let event = Event::capture(&live, semantic(&live), received)
        .unwrap_or_else(|e| panic!("capture: {e:?}"));
    let waiting = &mut this.notifications.waiting;
    waiting.push_back((event, target.clone()));
    this.collect_notifications(cx);
}

/// The fixture's agent and a second one beside it.
fn two(this: &mut Smoke) -> [TargetContext; 2] {
    let one = current_target(this);
    edit(this, |snapshot| {
        let mut agent = snapshot.agents[0].clone();
        agent.pane_id = OTHER.into();
        snapshot.agents.push(agent);
        let mut pane = snapshot.panes[0].clone();
        pane.pane_id = OTHER.into();
        snapshot.panes.push(pane);
    });
    let mut other = one.clone();
    other.pane = Some(OTHER.into());
    [one, other]
}

/// "2 agents finished" goes once both work again, in either order.
#[gpui::test]
fn a_joined_finish_goes_once_every_agent_works_again(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        for (route, order) in [
            (Route::System, [0, 1]),
            (Route::System, [1, 0]),
            (Route::Toast, [0, 1]),
            (Route::Toast, [1, 0]),
        ] {
            this.notifications.invalidate();
            this.notifications.policy.route = route;
            let targets = two(this);
            for target in &targets {
                say(this, target.pane.as_deref(), AgentStatus::Done);
                // The system still has an earlier request.
                this.notifications.sending = true;
                finish(this, target, cx);
            }
            let told = |this: &Smoke| {
                let state = &this.notifications;
                state.outbox.len() + usize::from(state.toast.is_some())
            };
            assert_eq!(told(this), 1, "{route:?} one for both");
            let [first, second] = order.map(|at| targets[at].pane.as_deref());
            say(this, first, AgentStatus::Working);
            for _ in 0..3 {
                this.notifications.sending = true;
                this.collect_notifications(cx);
            }
            assert_eq!(told(this), 1, "{route:?} {order:?}: the other finished");
            say(this, second, AgentStatus::Working);
            this.collect_notifications(cx);
            assert_eq!(told(this), 0, "{route:?} {order:?}: nobody finished");
            assert!(this.notifications.posted.is_empty());
        }
    });
}

/// One that the system kept over a lost link is taken back when the link is
/// there again and its agent works.
#[gpui::test]
fn a_finish_kept_for_a_lost_link_is_taken_back(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::System;
        let target = current_target(this);
        say(this, target.pane.as_deref(), AgentStatus::Done);
        finish(this, &target, cx);
        let tag = this.notifications.posted[0].tag.clone();
        this.notifications.leave();
        this.collect_notifications(cx);
        let kept = this.notifications.away.kept.len();
        assert_eq!(kept, 1, "it is true as long as the agent rests");
        say(this, target.pane.as_deref(), AgentStatus::Working);
        this.collect_notifications(cx);
        assert!(!this.notifications.tap_away(&tag, Instant::now()));
    });
}

/// A day of finished agents, each tapped, leaves nothing behind.
#[gpui::test]
fn a_told_finish_leaves_nothing_behind(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::System;
        let target = current_target(this);
        say(this, target.pane.as_deref(), AgentStatus::Done);
        for _ in 0..100 {
            finish(this, &target, cx);
            while let Some(tag) = this.notifications.posted.front().map(|p| p.tag.clone()) {
                this.open_notification_at(&tag, false, Instant::now(), 0, cx);
                this.notifications.posted.retain(|p| p.tag != tag);
            }
        }
        this.collect_notifications(cx);
        let left = this.notifications.finished.len();
        assert!(left <= 1, "{left} tags of notifications that are gone");
    });
}

/// A later finish starts a new count; the earlier "2 agents finished" still
/// stands for the one that rests.
#[gpui::test]
fn an_earlier_joined_finish_stays_for_its_other_agent(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.notifications.policy.route = Route::System;
        let targets = two(this);
        for target in &targets {
            say(this, target.pane.as_deref(), AgentStatus::Done);
            this.notifications.sending = true;
            finish(this, target, cx);
        }
        let tag = this.notifications.posted[1].tag.clone();
        // As the next finish does once the time to join is over.
        this.notifications.joins.clear();
        say(this, targets[1].pane.as_deref(), AgentStatus::Working);
        this.collect_notifications(cx);
        let mut left = this.notifications.posted.iter();
        assert!(left.any(|posted| posted.tag == tag), "the first rests");
    });
}
