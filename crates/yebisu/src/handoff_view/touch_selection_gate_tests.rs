#![cfg(any())] // PORTING: not adapted to the input port yet
//! T6, T11: each gate on a touch's start, through GPUI's real dispatch
//! where the gate is a property of the window (hit testing, overlays,
//! another listener's claim), each beside a positive control on the same
//! surface. A refused start leaves no owner and no range.
use super::touch_selection_fixture::*;
use crate::app::Smoke;
use gpui::{
    DispatchPhase, Entity, Modifiers, Pixels, Point, TestAppContext, TouchDragEvent, TouchPhase,
    VisualTestContext, point, px,
};

/// Whether a contact landing at `at`, with input made ready first, is
/// claimed; the contact is then cancelled, which drops what it claimed.
fn claims(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: Point<Pixels>) -> bool {
    ready(view, cx);
    claims_as_is(view, cx, at)
}

/// As `claims`, without readying input first.
fn claims_as_is(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: Point<Pixels>) -> bool {
    touch(cx, 90, TouchPhase::Started, at);
    let claimed = owned(view, cx);
    assert_eq!(
        claimed,
        range(view, cx).is_some_and(|r| r.2),
        "an owner always has an active range and only then: {}",
        why(view, cx, at)
    );
    touch(cx, 90, TouchPhase::Cancelled, at);
    assert!(!owned(view, cx));
    claimed
}

/// Select off: neither Start: Drag nor Start: Select lets a finger claim;
/// Select on does.
#[gpui::test]
fn only_explicit_select_mode_claims_a_finger(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-gate-mode");
    let at = cell(&view, cx, 10, 5);
    for drag_select in [true, false] {
        view.update(cx, |this, _| this.handoff.drag_select = drag_select);
        ready(&view, cx);
        assert!(!claims(&view, cx, at), "Start: Drag {drag_select} claimed");
        assert_eq!(range(&view, cx), None);
    }
    select_on(&view, cx);
    assert!(claims(&view, cx, at), "Select on did not claim");
}

type Set = fn(&mut Smoke, bool);

/// Window, input and target states, each refusing alone.
#[gpui::test]
fn each_state_gate_refuses_alone(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-gate-state");
    let at = cell(&view, cx, 10, 5);
    let cases: [(&str, Set); 2] = [
        ("size hold", |this, on| {
            this.terminal.input.hold_for_size(on)
        }),
        ("no stamp", |this, on| {
            // Select turned on while suspended: Select is on, the stamp is
            // not, and the destination stays ready.
            this.terminal.reconnect.suspended = on;
            this.sync_handoff();
            if on {
                this.toggle_selection();
            }
        }),
    ];
    for (name, set) in cases {
        select_on(&view, cx);
        assert!(claims(&view, cx, at), "{name}: positive control");
        view.update(cx, |this, _| set(this, true));
        ready(&view, cx);
        assert!(
            view.read_with(cx, |this, _| this.handoff.select_mode),
            "{name}: Select must stay on so only this gate decides"
        );
        assert!(!claims(&view, cx, at), "{name}: claimed");
        view.update(cx, |this, _| set(this, false));
    }
    // Inactive window.
    select_on(&view, cx);
    cx.deactivate_window();
    assert!(!claims(&view, cx, at), "inactive window claimed");
    cx.update(|window, _| window.activate_window());
    assert!(claims(&view, cx, at), "active window: positive control");
    // Input not ready: the painted size has no matching frame yet.
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.terminal.size.is_some()));
    assert!(!claims_as_is(&view, cx, at), "unready input claimed");
    ready(&view, cx);
    assert!(claims(&view, cx, at), "ready again: positive control");
    // Inside the terminal's canvas but in its left padding, outside the
    // grid, at mid height, clear of the bars along the top.
    let padding = view.read_with(cx, |this, _| {
        let grid = this.terminal.geometry.grid;
        grid.origin + point(px(-3.), grid.size.height / 2.)
    });
    assert!(!claims(&view, cx, padding), "padding claimed");
    assert_eq!(range(&view, cx), None);
}

/// T6: inherited gates. Each of these clears the stamp or the
/// destination's readiness, so Select is off or input unready at the
/// start; none of them is repeated in the adapter.
#[gpui::test]
fn sheets_find_and_palette_keep_their_touches(cx: &mut TestAppContext) {
    let cases: [(&str, Set); 2] = [
        ("find paused", |this, on| this.find_handoff.paused = on),
        ("navigating", |this, on| {
            this.terminal.navigating = on.then(|| crate::board::Navigation {
                boot: "boot-v1".into(),
                revision: 0,
                target: crate::board::Target::Command,
                request: "touch-gate".into(),
            })
        }),
    ];
    for (name, set) in cases {
        let (view, cx, _wire) = connected(cx, "touch-gate-inherited");
        let at = cell(&view, cx, 10, 5);
        select_on(&view, cx);
        assert!(claims(&view, cx, at), "{name}: positive control");
        view.update(cx, |this, _| set(this, true));
        assert!(!claims(&view, cx, at), "{name}: claimed");
    }
    let (view, cx, _wire) = connected(cx, "touch-gate-sheet");
    let at = cell(&view, cx, 10, 5);
    select_on(&view, cx);
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    assert!(!claims(&view, cx, at), "settings sheet: claimed");

    let (view, cx, _wire) = connected(cx, "touch-gate-palette");
    let at = cell(&view, cx, 10, 5);
    select_on(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.toggle_palette(window, cx).is_ok());
        })
    });
    cx.run_until_parked();
    assert!(!claims(&view, cx, at), "palette: claimed");
}

/// T11: Command held on a keyboard the window trusts leaves the touch to
/// the link path; a stale Command from before the scene left does not.
#[gpui::test]
fn trusted_command_declines_and_a_stale_one_selects(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-gate-command");
    let at = cell(&view, cx, 10, 5);
    select_on(&view, cx);
    let command = Modifiers {
        platform: true,
        ..Modifiers::default()
    };
    cx.simulate_modifiers_change(command);
    assert!(!claims(&view, cx, at), "trusted Command claimed");
    view.update(cx, |this, _| {
        this.terminal.link_hover.observe_active(false);
        this.terminal.link_hover.observe_active(true);
    });
    assert!(claims(&view, cx, at), "a stale Command must not decline");
    cx.simulate_modifiers_change(Modifiers::default());
}

/// Only the bubble phase starts a range; GPUI dispatches both.
#[gpui::test]
fn only_the_bubble_phase_claims(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-gate-phase");
    let at = cell(&view, cx, 10, 5);
    select_on(&view, cx);
    let start = |phase: DispatchPhase, cx: &mut VisualTestContext| {
        // Any dispatch clears an earlier `prevent_default`.
        cx.simulate_modifiers_change(Modifiers::default());
        ready(&view, cx);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let event = TouchDragEvent {
                    phase: TouchPhase::Started,
                    start_position: at,
                    position: at,
                };
                this.touch_selection(&event, phase, true, window, cx)
            })
        });
    };
    start(DispatchPhase::Capture, cx);
    assert!(!owned(&view, cx), "capture phase claimed");
    start(DispatchPhase::Bubble, cx);
    assert!(owned(&view, cx), "bubble phase: positive control");
}

/// T6: an occluding control, a front layer and another listener's claim
/// over the terminal each keep the touch; the control under the finger
/// still gets its tap, and a touch beside it selects.
#[gpui::test]
fn overlays_and_earlier_claims_keep_their_touches(cx: &mut TestAppContext) {
    for (name, cover) in [
        ("occluding control", Cover::Occlude),
        ("front layer", Cover::Front),
        ("earlier claim", Cover::Claimer),
    ] {
        let (view, cx, _wire) = connected(cx, "touch-gate-overlay");
        let at = cell(&view, cx, 10, 5);
        let (_, hits) = overlay(&view, cx, at, cover, true);
        select_on(&view, cx);
        let over = at + point(px(30.), px(20.));
        assert!(!claims(&view, cx, over), "{name}: claimed under it");
        if cover == Cover::Claimer {
            assert_eq!(*hits.borrow(), 1, "{name}: the listener saw no start");
        } else {
            ready(&view, cx);
            touch(cx, 91, TouchPhase::Started, over);
            touch(cx, 91, TouchPhase::Ended, over);
            cx.run_until_parked();
            assert_eq!(*hits.borrow(), 1, "{name}: lost its tap");
            assert_eq!(
                range(&view, cx),
                None,
                "{name}: the tap reached the terminal"
            );
        }
        let beside = cell(&view, cx, 30, 12);
        assert!(
            claims(&view, cx, beside),
            "{name}: positive control beside it"
        );
    }
}
