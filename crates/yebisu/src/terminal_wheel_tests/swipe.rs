//! What still scrolls while a swipe is an arrow key (issue 2082): a trackpad
//! does, a finger and the momentum after it do not.
use super::*;

fn scroll_from(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    source: ScrollSource,
    phases: &[TouchPhase],
) {
    let at = over(view, cx, FOCUSED);
    let row = cell_height(view, cx);
    for phase in phases {
        ready(view, cx);
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: pixels(0., 2. * row),
            modifiers: Modifiers::none(),
            touch_phase: *phase,
            source,
        });
    }
    cx.run_until_parked();
}

#[gpui::test]
fn issue_2082_only_a_finger_stops_scrolling(cx: &mut TestAppContext) {
    use ScrollSource::{Pointer, Touch};
    use TouchPhase::{Ended, Moved, Started};
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|_| {}));
    let scrolls = |cx: &mut VisualTestContext, source, phases: &[TouchPhase]| {
        scroll_from(&view, cx, source, phases);
        !wheels(&view, cx, &wire).is_empty()
    };
    assert!(scrolls(cx, Touch, &[Started, Moved, Ended]));
    view.update(cx, |this, cx| this.toggle_swipe_arrows(cx));
    assert!(!scrolls(cx, Touch, &[Started, Moved, Ended]));
    // GPUI goes on with these after the finger left the screen.
    assert!(!scrolls(cx, Touch, &[Moved, Moved, Ended]), "it coasts");
    assert!(scrolls(cx, Pointer, &[Started, Moved, Ended]), "a trackpad");
    view.update(cx, |this, cx| this.toggle_swipe_arrows(cx));
    assert!(scrolls(cx, Touch, &[Started, Moved, Ended]));
}
