//! Selecting with a finger in a pane of a Herdr 2 tab that has not the focus.
use super::*;
use gpui::{TouchEvent, TouchId};

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(77),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

/// The cells selected, and the pane they are all in.
fn chosen(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<(u16, u16, Option<usize>)> {
    view.read_with(cx, |this, _| {
        let selection = this.copyable_selection()?;
        let surface = this.terminal.live.surface.as_ref()?;
        let inside = |(x, y): (u16, u16)| {
            let mut panes = surface.panes.iter();
            panes.position(|pane| crate::terminal::in_rect(pane.inner_rect, x, y))
        };
        let pane = inside(selection.anchor).filter(|_| {
            // Every drawn cell, not only the ends.
            let shape = this.terminal.shape;
            let drawn = shape.highlights(selection, surface);
            let at = inside(selection.anchor);
            let mut cells = drawn
                .iter()
                .flat_map(|h| h.columns.clone().map(move |column| (column, h.row)));
            !drawn.is_empty() && cells.all(|cell| inside(cell) == at)
        });
        Some((selection.anchor.0, selection.end.0, pane))
    })
}

/// Select mode's drag, and touch and hold, then drag: both take cells of the
/// pane under the finger alone, and the focus stays where it was.
#[gpui::test]
fn a_finger_selects_in_a_herdr_2_pane_without_moving_the_focus(cx: &mut TestAppContext) {
    let (view, cx, wire) = three_panes(cx, "finger-select");
    cx.update(|window, _| window.activate_window());
    arrives(&view, cx, 2, "the new pane has the focus");
    let from = places(&view, cx, 0).0;
    // Over the edge, into the next pane, and two rows down.
    let to = places(&view, cx, 1).0 + point(px(0.), px(50.));
    for hold in [false, true] {
        if !hold {
            view.update(cx, |this, _| this.toggle_selection());
            cx.run_until_parked();
        }
        finger(cx, TouchPhase::Started, from);
        if hold {
            cx.executor().advance_clock(Duration::from_millis(600));
            cx.run_until_parked();
        }
        for step in 1..=4 {
            finger(
                cx,
                TouchPhase::Moved,
                from + (to - from) * (step as f32 / 4.),
            );
        }
        finger(cx, TouchPhase::Ended, to);
        cx.run_until_parked();
        let (start, end, pane) =
            chosen(&view, cx).unwrap_or_else(|| panic!("nothing selected, hold {hold}"));
        assert!(start != end, "hold {hold}");
        assert_eq!(pane, Some(0), "hold {hold}: cells of another pane");
        stays(&view, cx, 2, "a finger's selection");
        assert!(chosen(&view, cx).is_some(), "it lasts, hold {hold}");
        view.update(cx, |this, _| this.end_selection());
        cx.run_until_parked();
    }
    typed(&view, cx, &wire, "after");
    stays(&view, cx, 2, "typing after it");
}
