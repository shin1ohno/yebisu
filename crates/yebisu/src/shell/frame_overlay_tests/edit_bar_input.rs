use super::*;
use gpui::{TouchEvent, TouchId, TouchPhase};

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, position: gpui::Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

#[gpui::test]
fn edit_bar_copy_receives_coordinate_touch_and_pointer(cx: &mut TestAppContext) {
    for is_touch in [true, false] {
        let (view, cx) = terminal(cx);
        view.update(cx, |this, _| this.handoff.selection = Some(selection(this)));
        redraw(&view, cx);
        let at = bounds(cx, "edit-bar-copy").center();
        if is_touch {
            touch(cx, TouchPhase::Started, at);
            touch(cx, TouchPhase::Ended, at);
        } else {
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        }
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |this, _| this.handoff.clipboard_writes),
            1,
            "touch={is_touch}"
        );
        assert!(view.read_with(cx, |this, _| this.handoff.selection.is_some()));
    }
}
