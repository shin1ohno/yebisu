//! What goes wrong around a swipe, a pin and an Esc: a core restarts, a worker
//! stops, a link is slow, the list goes away under the finger.
use super::*;
use crate::{
    core::escape::{Elsewhere, set_test_escaper},
    shell::sidebar::tests::agent_menu::{H2_ROW, end_herdr2, herdr2},
};
use serde_json::json;
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::Duration;

const FAR: &str = r"sidebar-core-agent-pro-dev-space-7\u{0}t9";

fn far(view: &Entity<Smoke>, cx: &mut VisualTestContext, core_id: &str, title: &str) {
    let status = json!({"app": "claude", "state": "working", "title": title});
    let line = json!(["space-7", [core_id, [
        {"address": "t9", "state": "live", "status": status, "labels": {}},
    ], 70]]);
    view.update(cx, |this, cx| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        core.publish_discovery(None, "pro-dev", format!("{line}\n").as_bytes())
            .unwrap_or_else(|error| panic!("{error}"));
        this.note_inbox_update();
        this.poll_inbox(cx);
        cx.notify();
    });
    cx.run_until_parked();
}

fn escapes(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| format!("{:?}", this.shell.inbox.escapes))
}

/// The worker stops with Esc commands still queued.
#[gpui::test]
fn a_worker_that_stops_gives_its_places_back(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "attack-leak");
    tick(&view, cx);
    let (entered, arrived) = mpsc::sync_channel(1);
    let (release, resume) = mpsc::sync_channel(1);
    view.update(cx, |this, _| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        core.send(crate::core::Command::PauseInput(
            crate::handoff::PublicationGate {
                entered,
                release: resume,
            },
        ))
        .unwrap_or_else(|error| panic!("{error}"));
    });
    arrived
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or_else(|e| panic!("{e}"));
    for _ in 0..4 {
        swipe(cx, H2_ROW, -200., 0.);
        cx.executor().advance_clock(Duration::from_millis(600));
        tick(&view, cx);
    }
    let queued = escapes(&view, cx);
    assert!(queued.matches("t2").count() > 0, "{queued}");
    // The owner switches session: the old one is retired.
    view.update(cx, |this, _| drop(this.terminal.core.take()));
    let _ = release.send(());
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..5 {
        cx.executor().advance_clock(Duration::from_secs(6));
        tick(&view, cx);
    }
    let after = escapes(&view, cx);
    let _ = std::fs::remove_dir_all(&root);
    assert!(after.contains("on_the_way: {}"), "{after}");
}

/// The far session's server restarted under the finger; `t9` is another agent.
#[gpui::test]
fn an_esc_never_reaches_a_restarted_cores_agent(cx: &mut TestAppContext) {
    static ASKED: Mutex<Vec<Elsewhere>> = Mutex::new(Vec::new());
    let (view, _receipts, root, cx) = herdr2(cx, "attack-core");
    let _escaper = set_test_escaper(
        "pro-dev",
        Arc::new(|target| {
            ASKED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(target.clone());
            Ok(())
        }),
    );
    far(&view, cx, "core-7", "old");
    let from = pull(cx, FAR, -200., 0.);
    far(&view, cx, "core-8", "new");
    touch(cx, TouchPhase::Ended, from + gpui::point(px(-200.), px(0.)));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(200));
    end_herdr2(&view, cx, &root);
    let asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(asked.is_empty(), "{asked:?}");
}

/// The same for a pin.
#[gpui::test]
fn a_pin_never_reaches_a_restarted_cores_agent(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "attack-pin");
    far(&view, cx, "core-7", "old");
    let from = pull(cx, FAR, 200., 0.);
    far(&view, cx, "core-8", "new");
    touch(cx, TouchPhase::Ended, from + gpui::point(px(200.), px(0.)));
    cx.run_until_parked();
    let id = id("pro-dev", HerdrKind::Herdr2, "space-7\0t9");
    let pinned = view.read_with(cx, |this, _| this.shell.sidebar.is_agent_pinned(&id, ""));
    end_herdr2(&view, cx, &root);
    assert!(!pinned);
}

/// The first Esc is still on its way when the person swipes again.
#[gpui::test]
fn a_slow_esc_is_not_doubled(cx: &mut TestAppContext) {
    static ASKED: Mutex<usize> = Mutex::new(0);
    let (view, _receipts, root, cx) = herdr2(cx, "attack-double");
    let _escaper = set_test_escaper(
        "pro-dev",
        Arc::new(|_| {
            *ASKED.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            std::thread::sleep(Duration::from_millis(1500));
            Ok(())
        }),
    );
    far(&view, cx, "core-7", "far");
    swipe(cx, FAR, -200., 0.);
    cx.executor().advance_clock(Duration::from_millis(600));
    swipe(cx, FAR, -200., 0.);
    std::thread::sleep(Duration::from_millis(200));
    end_herdr2(&view, cx, &root);
    assert_eq!(*ASKED.lock().unwrap_or_else(PoisonError::into_inner), 1);
}

const ROW: &str = "sidebar-agent-a-w1:p1";

fn one(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    says(
        view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 4)],
    );
}

/// A slow sideways pull is no long press.
#[gpui::test]
fn a_slow_swipe_opens_no_menu(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    one(&view, cx);
    let from = pull(cx, ROW, 60., 0.);
    cx.executor().advance_clock(Duration::from_millis(700));
    cx.run_until_parked();
    assert!(cx.debug_bounds("sidebar-agent-menu").is_none());
    touch(cx, TouchPhase::Ended, from + gpui::point(px(60.), px(0.)));
}

/// The list goes away under the finger and comes back.
#[gpui::test]
fn a_row_is_not_stuck_after_its_list_went(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    one(&view, cx);
    let home = cx.debug_bounds(ROW).unwrap_or_default().left();
    let from = pull(cx, ROW, 60., 0.);
    cx.simulate_resize(size(px(400.), px(1000.)));
    cx.run_until_parked();
    tick(&view, cx);
    let gone = cx.debug_bounds(ROW).is_none();
    touch(cx, TouchPhase::Ended, from + gpui::point(px(60.), px(0.)));
    cx.run_until_parked();
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.executor().advance_clock(Duration::from_secs(1));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(gone, "the premise");
    assert_eq!(cx.debug_bounds(ROW).unwrap_or_default().left(), home);
}

/// A trackpad's fling with its coast runs nothing.
#[gpui::test]
fn a_trackpad_fling_runs_nothing(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    one(&view, cx);
    let at = cx.debug_bounds(ROW).unwrap_or_default().center();
    for (phase, dx) in [
        (TouchPhase::Started, 0.),
        (TouchPhase::Moved, 150.),
        (TouchPhase::Moved, 150.),
        (TouchPhase::Ended, 0.),
        (TouchPhase::Moved, 90.),
        (TouchPhase::Moved, 90.),
        (TouchPhase::Ended, 0.),
    ] {
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(dx), px(0.))),
            touch_phase: phase,
            ..Default::default()
        });
        cx.run_until_parked();
    }
    assert_eq!(rows(&view, cx), ["Done: One*"]);
}
