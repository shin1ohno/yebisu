//! The notification panel lies over the terminal: a press on it stays there.
use super::*;

#[gpui::test]
fn a_press_on_the_toast_is_not_for_the_terminal_under_it(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    view.update(cx, |this, cx| {
        this.notifications.fail(crate::notifications::Failure::Busy);
        cx.notify();
    });
    cx.run_until_parked();
    let panel = bounds(cx, "notification-panel");
    let under = bounds(cx, "terminal-input");
    assert!(under.contains(&panel.center()), "{panel:?} in {under:?}");
    let touched = |cx: &mut VisualTestContext, at| {
        view.update(cx, |this, _| {
            this.handoff.selection = None;
            this.terminal.size = None;
        });
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        let started = view.read_with(cx, |this, _| this.handoff.selection.is_some());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        started
    };
    let beside = point(panel.left() - px(40.), panel.center().y);
    assert!(touched(cx, beside), "positive control: beside it");
    assert!(!touched(cx, panel.center()), "through the panel");
}
