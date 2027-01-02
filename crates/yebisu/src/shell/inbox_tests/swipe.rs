//! F03: a finger's swipe to the right marks read, then pins or unpins; the
//! button under a short swipe; what a swipe must leave alone.
use super::*;
use crate::shell::search::tests as peer;

const ROW: &str = "sidebar-agent-a-w1:p1";
const BUTTON: &str = "sidebar-agent-a-w1:p1-action";

fn done(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    says(
        view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 4)],
    );
}

fn pinned(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    let id = id("a", HerdrKind::Herdr1, "w1:p1");
    view.read_with(cx, |this, _| {
        this.shell.sidebar.is_agent_pinned(&id, "boot-v1")
    })
}

/// The first swipe reads, the second pins, the third unpins, in AGENTS and
/// in the Inbox.
#[gpui::test]
fn a_swipe_right_reads_then_pins_then_unpins(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    for inbox in [false, true] {
        if inbox {
            show_inbox(&view, cx);
        }
        let seq = if inbox { 5 } else { 4 };
        says(
            &view,
            cx,
            "a",
            &[agent("w1:p1", "One", AgentStatus::Done, seq)],
        );
        assert_eq!(rows(&view, cx), ["Done: One*"]);
        swipe(cx, ROW, 200., 0.);
        assert_eq!(rows(&view, cx), ["Idle: One"], "read");
        assert!(!pinned(&view, cx), "one swipe does one thing");
        swipe(cx, ROW, 200., 0.);
        assert!(pinned(&view, cx));
        swipe(cx, ROW, 200., 0.);
        assert!(!pinned(&view, cx));
    }
}

/// A short swipe only uncovers the button; a tap on it runs the action, a
/// tap on the row closes it and opens nothing.
#[gpui::test]
fn a_short_swipe_shows_a_button_that_works_at_the_next_tap(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    done(&view, cx);
    swipe(cx, ROW, 60., 0.);
    assert_eq!(rows(&view, cx), ["Done: One*"], "nothing ran yet");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let row = cx.debug_bounds(ROW).unwrap_or_default();
    let button = cx.debug_bounds(BUTTON).unwrap_or_default();
    assert_eq!(button.size.width, px(88.));
    assert_eq!(row.left() - button.left(), px(88.), "the row moved aside");

    tap(cx, ROW);
    view.read_with(cx, |this, _| {
        assert!(this.shell.inbox.swipes.open_row().is_none(), "closed");
        assert_eq!(this.board.selection, 0, "and opened nothing");
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    swipe(cx, ROW, 60., 0.);
    tap(cx, BUTTON);
    assert_eq!(rows(&view, cx), ["Idle: One"], "the button ran");
}

/// A vertical pan that starts on a row scrolls the list and does nothing to
/// the row; a sideways one leaves the list where it is.
#[gpui::test]
fn a_vertical_pan_scrolls_and_a_sideways_one_does_not(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let names = (0..40).map(|n| format!("w1:p{n}")).collect::<Vec<_>>();
    let many = names
        .iter()
        .map(|pane| agent(pane, pane, AgentStatus::Done, 4))
        .collect::<Vec<_>>();
    says(&view, cx, "a", &many);
    show_inbox(&view, cx);
    let top =
        |cx: &mut VisualTestContext| cx.debug_bounds("sidebar-list").unwrap_or_default().top();
    let before = top(cx);
    swipe(cx, "sidebar-agent-a-w1:p11", -60., 20.);
    assert_eq!(top(cx), before, "a sideways swipe moves no list");
    swipe(cx, "sidebar-agent-a-w1:p12", 10., -120.);
    assert!(top(cx) < before, "the list scrolled");
    assert_eq!(
        rows(&view, cx).iter().filter(|r| r.ends_with('*')).count(),
        40
    );
}

/// The system takes the touch away: the row goes back, nothing runs.
#[gpui::test]
fn a_cancelled_swipe_does_nothing(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    done(&view, cx);
    let from = pull(cx, ROW, 200., 0.);
    touch(cx, TouchPhase::Cancelled, from);
    cx.run_until_parked();
    assert_eq!(rows(&view, cx), ["Done: One*"]);
    view.read_with(cx, |this, _| {
        assert!(this.shell.inbox.swipes.open_row().is_none());
    });
}

/// The list reorders under the finger: the action runs on the row the finger
/// took, not on the one that is there now.
#[gpui::test]
fn a_reorder_under_the_finger_keeps_the_swiped_agent(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let two = |view: &Entity<Smoke>, cx: &mut VisualTestContext, second: AgentStatus| {
        says(
            view,
            cx,
            "a",
            &[
                agent("w1:p1", "One", AgentStatus::Done, 4),
                agent(
                    "w1:p2",
                    "Two",
                    second,
                    if second == AgentStatus::Done { 4 } else { 5 },
                ),
            ],
        );
    };
    two(&view, cx, AgentStatus::Done);
    let from = pull(cx, ROW, 200., 0.);
    two(&view, cx, AgentStatus::Blocked);
    cx.run_until_parked();
    touch(cx, TouchPhase::Ended, from + gpui::point(px(200.), px(0.)));
    cx.run_until_parked();
    assert_eq!(rows(&view, cx), ["Needs you: Two", "Idle: One"]);
}

/// The daemon restarted between the press and the lift: the row is gone and
/// its swipe with it.
#[gpui::test]
fn a_swipe_on_a_restarted_daemon_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    done(&view, cx);
    let from = pull(cx, ROW, 200., 0.);
    view.update(cx, |this, cx| {
        if let Some(terminal) = this.board.hidden.get_mut("a") {
            terminal.link.generation += 1;
        }
        this.poll_inbox(cx);
    });
    touch(cx, TouchPhase::Ended, from + gpui::point(px(200.), px(0.)));
    cx.run_until_parked();
    assert_eq!(rows(&view, cx), ["Done: One*"]);
}

/// A tap and a long press on a row do what they did before there were
/// swipes.
#[gpui::test]
fn a_tap_and_a_long_press_still_reach_the_row(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal(cx);
    tick(&view, cx);
    peer::requests(&receipts);
    tap(cx, "sidebar-agent-A-w1:p1");
    let focus = peer::requests(&receipts);
    assert_eq!(focus.iter().filter(|r| r.contains("w1:p1")).count(), 1);
    let at = cx.debug_bounds("sidebar-agent-A-w1:p1").unwrap_or_default();
    touch(cx, TouchPhase::Started, at.center());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(501));
    cx.run_until_parked();
    touch(cx, TouchPhase::Ended, at.center());
    assert!(cx.debug_bounds("sidebar-agent-menu").is_some());
}
