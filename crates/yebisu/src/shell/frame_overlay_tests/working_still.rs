//! A working agent is a still mark: while nothing arrives, an agent that
//! works for hours costs no redraw. The moving marks of other apps cost a
//! core or a GPU for as long as any agent worked (issues 1776 and 94).
use super::*;
use sheprd_client::protocol::AgentStatus;
use std::{cell::Cell, rc::Rc};

/// One period of the application's poll (app.rs).
const POLL: Duration = Duration::from_millis(33);

/// What was asked of the window: `cx.notify` calls and frames drawn.
pub(super) struct Costs {
    notified: Rc<Cell<usize>>,
    _watch: gpui::Subscription,
}

impl Costs {
    fn watch(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Self {
        let notified = Rc::new(Cell::new(0));
        let count = notified.clone();
        let watch = cx.update(|_, cx| cx.observe(view, move |_, _| count.set(count.get() + 1)));
        Self {
            notified,
            _watch: watch,
        }
    }

    pub(super) fn now(&self, view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (usize, u64) {
        let frames = view.read_with(cx, |this, _| this.find_handoff.frames);
        (self.notified.get(), frames)
    }

    /// Polls until the peer's last answers are drawn.
    pub(super) fn settle(&self, view: &Entity<Smoke>, cx: &mut VisualTestContext) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut quiet = 0;
        while quiet < 30 {
            assert!(
                Instant::now() < deadline,
                "the window keeps redrawing without news"
            );
            let before = self.now(view, cx);
            poll(cx);
            std::thread::sleep(Duration::from_millis(5));
            quiet = if self.now(view, cx) == before {
                quiet + 1
            } else {
                0
            };
        }
    }
}

/// One poll and one display frame, which an animation asks for each time it
/// draws; the test platform delivers none on its own.
fn poll(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// The window with its one agent and tab at work, drawn.
pub(super) fn working(cx: &mut TestAppContext) -> (Entity<Smoke>, Costs, &mut VisualTestContext) {
    let (view, cx) = terminal(cx);
    let costs = Costs::watch(&view, cx);
    costs.settle(&view, cx);
    let before = costs.now(&view, cx);
    all_agents(&view, cx, AgentStatus::Working);
    poll(cx);
    assert_ne!(
        costs.now(&view, cx),
        before,
        "positive control: a change is drawn"
    );
    costs.settle(&view, cx);
    (view, costs, cx)
}

/// The host says that every agent and tab is in `status` now.
pub(super) fn all_agents(view: &Entity<Smoke>, cx: &mut VisualTestContext, status: AgentStatus) {
    view.update(cx, |this, _| {
        let mut live = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("inbox: {e}"));
        let mut snapshot = live
            .snapshot
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("snapshot"));
        for agent in &mut snapshot.agents {
            agent.agent_status = status;
        }
        for tab in &mut snapshot.tabs {
            tab.agent_status = status;
        }
        live.snapshot = Some(Arc::new(snapshot));
        live.dirty = true;
    });
}

/// Every yellow dot of `side` drawn, in drawing order.
fn dots(cx: &mut VisualTestContext, side: f32) -> Vec<Bounds<gpui::ScaledPixels>> {
    let yellow = gpui::Hsla::from(gpui::rgb(crate::shell::style::color::YELLOW));
    cx.update(|window, _| {
        let side = gpui::ScaledPixels::from(side * window.scale_factor());
        window
            .painted_quads()
            .iter()
            .filter(|quad| quad.bounds.size == size(side, side))
            .filter(|quad| quad.background == yellow.into())
            .map(|quad| quad.bounds)
            .collect()
    })
}

#[gpui::test]
fn issue_1776_a_working_agent_in_the_sidebar_costs_no_redraw(cx: &mut TestAppContext) {
    let (view, costs, cx) = working(cx);
    let marks = dots(cx, crate::shell::style::metric::DOT);
    assert!(!marks.is_empty(), "no Working mark in the sidebar");
    let before = costs.now(&view, cx);
    for _ in 0..61 {
        poll(cx);
    }
    assert_eq!(costs.now(&view, cx), before, "redraws in 2 s without news");
    assert_eq!(dots(cx, crate::shell::style::metric::DOT), marks);
}

#[gpui::test]
fn issue_94_a_working_tab_costs_no_redraw(cx: &mut TestAppContext) {
    let (view, costs, cx) = working(cx);
    let dot = "shell-selected-tab-status-dot";
    let mark = bounds(cx, dot);
    let before = costs.now(&view, cx);
    for _ in 0..91 {
        poll(cx);
    }
    assert_eq!(costs.now(&view, cx), before, "redraws in 3 s without news");
    assert_eq!(bounds(cx, dot), mark);
}
