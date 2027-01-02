//! A finger's sideways flick over the terminal. A program that reads the
//! mouse gets it as its sideways wheel, coast included. For any other pane it
//! moves nothing, and its coast must not take the tap that follows.
use super::*;
use crate::shell::swipe::touch::{flick, frames, tap};

/// A terminal whose frame has the size it asked for, so nothing holds input.
fn fitted(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected_with(cx, || mock_peer::connect_recorded(1));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.input.ready
    }) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the frame never fitted");
        std::thread::sleep(Duration::from_millis(5));
    }
    (view, cx, wire)
}

/// One pane over the whole frame, edited by `edit`; the frame keeps its size.
fn edited(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut PaneSurfacePane),
) {
    let mut only = view.read_with(cx, |this, _| {
        let Some(surface) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        pane(FOCUSED, 0, surface.frame.width, surface.frame.height)
    });
    edit(&mut only);
    install(view, cx, vec![only]);
}

fn tapped(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| this.handoff.passive_highlight)
}

/// One display frame of 16 ms.
fn frame(cx: &mut VisualTestContext) {
    let until = Instant::now() + Duration::from_millis(16);
    while Instant::now() < until {
        std::hint::spin_loop();
    }
    frames(cx, 1);
}

#[gpui::test]
fn a_tap_right_after_a_sideways_flick_is_a_tap(cx: &mut TestAppContext) {
    let (view, cx, wire) = fitted(cx);
    edited(&view, cx, |pane| pane.mouse_reporting = false);
    let middle = over(&view, cx, FOCUSED);
    // Apart, so that the second tap is no double tap.
    for (x, y) in [(-160., 0.), (160., 90.)] {
        let at = middle + point(px(0.), px(y));
        view.update(cx, |this, _| this.handoff.passive_highlight = false);
        flick(cx, at, x, 0., |_| {});
        frames(cx, 2);
        assert!(!tapped(&view, cx), "the flick itself was a tap");
        tap(cx, at);
        assert!(tapped(&view, cx), "the tap after a flick by {x} was lost");
    }
    assert_eq!(wheels(&view, cx, &wire), [], "the flick scrolled");
}

/// Nothing is taken from a program that reads the mouse.
#[gpui::test]
fn a_sideways_flick_still_coasts_in_a_program_that_reads_the_mouse(cx: &mut TestAppContext) {
    let (view, cx, wire) = fitted(cx);
    edited(&view, cx, |pane| pane.mouse_reporting = true);
    let at = over(&view, cx, FOCUSED);
    flick(cx, at, -160., 0., |_| {});
    assert!(
        view.read_with(cx, |this, _| this.terminal.input.ready),
        "input is held; the test would prove nothing"
    );
    let right = |sent: Vec<(String, ClientMouseKind, u16)>| {
        assert!(
            sent.iter()
                .all(|(_, kind, _)| *kind == ClientMouseKind::ScrollRight),
            "{sent:?}"
        );
        sent.len()
    };
    assert!(right(wheels(&view, cx, &wire)) > 0, "the flick");
    // Its first step alone is no coast: a stop would let that one through.
    for part in ["its first frames", "its coast"] {
        for _ in 0..6 {
            frame(cx);
        }
        assert!(right(wheels(&view, cx, &wire)) > 0, "{part}");
    }
}

/// A flick up scrolls nothing either while text is being composed.
#[gpui::test]
fn a_tap_right_after_a_flick_that_a_composition_holds_is_a_tap(cx: &mut TestAppContext) {
    let (view, cx, _wire) = fitted(cx);
    edited(&view, cx, |_| {});
    let at = over(&view, cx, FOCUSED);
    let marked = |view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str| {
        view.update(cx, |this, _| {
            this.terminal.input.fresh_gesture();
            if text.is_empty() {
                this.terminal.input.composition = Default::default();
            } else {
                this.terminal.input.mark(text, None);
            }
        });
    };
    marked(&view, cx, "か");
    flick(cx, at, 0., -200., |_| {});
    frames(cx, 2);
    marked(&view, cx, "");
    tap(cx, at);
    assert!(tapped(&view, cx), "the tap after a held flick was lost");
}
