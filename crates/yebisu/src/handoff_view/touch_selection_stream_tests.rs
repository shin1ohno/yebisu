#![cfg(any())] // PORTING: not adapted to the input port yet
//! T7, T8, T10: an owned touch stream ends when its cells stop meaning
//! what they meant (geometry, frame, destination), when the scene leaves,
//! and when a pointer takes over; phases of no owned stream change
//! nothing. Nothing reaches the terminal while a finger selects.
use super::touch_selection_fixture::*;
use crate::app::Smoke;
use gpui::{
    AppLifecyclePhase, DispatchPhase, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent,
    Keystroke, Modifiers, MouseButton, Pixels, Point, TestAppContext, TouchDragEvent, TouchPhase,
    VisualTestContext, point, px, size,
};
use sheprd_client::protocol::ClientPaneInputEvent;

/// A drag in Select mode from (1, 7), grown to (9, 8) and still down.
fn grown(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    select_on(view, cx);
    let start = cell(view, cx, 1, 7);
    let next = cell(view, cx, 9, 8);
    ready(view, cx);
    touch(cx, 20, TouchPhase::Started, start);
    touch(cx, 20, TouchPhase::Moved, next);
    assert_eq!(range(view, cx), Some(((1, 7), (9, 8), true)));
    assert!(owned(view, cx));
    start
}

/// After the stream was invalidated: no owner, no range, and the rest of
/// the contact neither revives nor copies it.
fn dropped(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str) {
    let before = writes(view, cx);
    let at = cell(view, cx, 14, 9);
    touch(cx, 20, TouchPhase::Moved, at);
    assert!(!owned(view, cx), "{name}: still owned");
    assert_eq!(range(view, cx), None, "{name}: range kept");
    touch(cx, 20, TouchPhase::Ended, at);
    assert_eq!(range(view, cx), None, "{name}: lift revived it");
    assert_eq!(writes(view, cx), before, "{name}: copied");
}

/// T7: a resize that moves the grid (geometry, same frame and stamp).
#[gpui::test]
fn a_geometry_change_drops_the_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t7-geometry");
    grown(&view, cx);
    let frame = view.read_with(cx, |this, _| {
        this.handoff.selection.as_ref().map(|s| s.frame.clone())
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref().map(|s| &s.frame);
        assert_eq!(surface, frame.as_deref(), "the frame must not change here");
    });
    dropped(&view, cx, "resize");
}

/// T7: the same stamp with a replaced frame, and a new destination.
#[gpui::test]
fn a_new_frame_or_destination_drops_the_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t7-frame");
    grown(&view, cx);
    let stamp = view.read_with(cx, |this, _| this.handoff.stamp.clone());
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        surface.frame.cells[0].symbol = "#".into();
        let surface = std::sync::Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        this.sync_handoff();
        assert!(
            this.handoff.stamp == stamp,
            "the stamp must not change here"
        );
    });
    dropped(&view, cx, "frame");
    let (view, cx, _wire) = connected(cx, "touch-t7-destination");
    grown(&view, cx);
    view.update(cx, |this, _| {
        this.terminal.link.generation = this.terminal.link.generation.wrapping_add(1);
        this.sync_handoff();
        assert!(!this.handoff.select_mode, "a new destination ends Select");
    });
    dropped(&view, cx, "destination");
}

/// T7: a front layer appearing over the start ends the stream at its
/// next phase.
#[gpui::test]
fn a_front_layer_over_the_start_drops_the_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t7-front");
    let corner = cell(&view, cx, 0, 6);
    let (shown, _) = overlay(&view, cx, corner, Cover::Front, false);
    let start = grown(&view, cx);
    shown.set(true);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let layer = cx
        .debug_bounds("touch-overlay")
        .unwrap_or_else(|| panic!("overlay not painted"));
    assert!(layer.contains(&start), "the overlay must cover the start");
    dropped(&view, cx, "front layer");
}

/// The scene leaving: window deactivation drops the range at once, an
/// inactive or background scene through the app's lifecycle adapter.
#[gpui::test]
fn focus_loss_and_lifecycle_drop_the_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-lifecycle");
    grown(&view, cx);
    cx.deactivate_window();
    assert!(!owned(&view, cx), "deactivation kept the owner");
    assert_eq!(range(&view, cx), None, "deactivation kept the range");
    cx.update(|window, _| window.activate_window());
    dropped(&view, cx, "deactivation");
    for phase in [AppLifecyclePhase::Inactive, AppLifecyclePhase::Background] {
        let (view, cx, _wire) = connected(cx, "touch-lifecycle-phase");
        grown(&view, cx);
        view.update(cx, |this, cx| this.lifecycle(phase, cx));
        assert!(!owned(&view, cx), "{phase:?} kept the owner");
        assert_eq!(range(&view, cx), None, "{phase:?} kept the range");
        view.update(cx, |this, cx| this.lifecycle(AppLifecyclePhase::Active, cx));
        dropped(&view, cx, "lifecycle");
    }
}

fn orphan(view: &Entity<Smoke>, cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let event = TouchDragEvent {
                phase,
                start_position: at,
                position: at + point(px(200.), px(40.)),
            };
            this.touch_selection(&event, DispatchPhase::Bubble, true, window, cx)
        })
    });
}

/// T8: phases of no owned stream leave a pointer's selection alone.
#[gpui::test]
fn orphan_touch_phases_leave_a_pointer_selection_alone(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t8-orphan");
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    let at = cell(&view, cx, 1, 7);
    let end = cell(&view, cx, 6, 7);
    ready(&view, cx);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    assert_eq!(range(&view, cx), Some(((1, 7), (6, 7), true)));
    for phase in [TouchPhase::Moved, TouchPhase::Ended, TouchPhase::Cancelled] {
        orphan(&view, cx, phase, at);
        assert_eq!(range(&view, cx), Some(((1, 7), (6, 7), true)), "{phase:?}");
        assert_eq!(writes(&view, cx), 0, "{phase:?} copied");
    }
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(range(&view, cx), Some(((1, 7), (6, 7), false)));
    assert_eq!(writes(&view, cx), 1, "the pointer's release copies once");
}

/// T8: a pointer press during a touch stream retires it; the pointer's
/// drag completes, and the finger's late phases change nothing.
#[gpui::test]
fn a_pointer_press_retires_the_touch_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t8-pointer");
    grown(&view, cx);
    let at = cell(&view, cx, 2, 10);
    let end = cell(&view, cx, 5, 10);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    assert!(!owned(&view, cx), "the pointer press kept the touch owner");
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(range(&view, cx), Some(((2, 10), (5, 10), false)));
    assert_eq!(writes(&view, cx), 1);
    let late = cell(&view, cx, 30, 12);
    touch(cx, 20, TouchPhase::Moved, late);
    touch(cx, 20, TouchPhase::Ended, late);
    assert_eq!(range(&view, cx), Some(((2, 10), (5, 10), false)));
    assert_eq!(writes(&view, cx), 1, "the finger's lift copied");
}

/// T8: a pointer press on the terminal's padding, outside the grid,
/// starts no selection of its own but still ends the finger's stream.
#[gpui::test]
fn a_pointer_press_in_the_padding_retires_the_touch_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t8-padding");
    grown(&view, cx);
    // The left padding at mid height, clear of the bars along the top.
    let padding = view.read_with(cx, |this, _| {
        let grid = this.terminal.geometry.grid;
        grid.origin + point(px(-3.), grid.size.height / 2.)
    });
    cx.simulate_mouse_down(padding, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(padding, MouseButton::Left, Modifiers::default());
    dropped(&view, cx, "padding press");
}

/// T8: while a finger owns the range, pointer moves and releases (a
/// trackpad resting beside it) neither move nor finish it; a second
/// finger cannot take it over.
#[gpui::test]
fn pointer_events_and_a_second_finger_leave_the_touch_range(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t8-interference");
    let start = grown(&view, cx);
    cx.simulate_mouse_move(
        start + point(px(300.), px(0.)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(
        range(&view, cx),
        Some(((1, 7), (9, 8), true)),
        "pointer move"
    );
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    assert_eq!(range(&view, cx), Some(((1, 7), (9, 8), true)), "pointer up");
    assert_eq!(writes(&view, cx), 0);
    let second = cell(&view, cx, 40, 15);
    touch(cx, 21, TouchPhase::Started, second);
    touch(cx, 21, TouchPhase::Moved, second + point(px(80.), px(0.)));
    assert_eq!(
        range(&view, cx),
        Some(((1, 7), (9, 8), true)),
        "second finger"
    );
    let lift = cell(&view, cx, 3, 9);
    touch(cx, 20, TouchPhase::Ended, lift);
    touch(cx, 21, TouchPhase::Ended, second);
    assert_eq!(range(&view, cx), Some(((1, 7), (3, 9), false)));
    assert_eq!(writes(&view, cx), 1);
}

fn letter(view: &Entity<Smoke>, cx: &mut VisualTestContext, key: &'static str) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("key: {e}"));
            this.input_key_down(
                &KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            this.terminal.size = None;
            this.sync_input(None, cx);
            this.replace_text_in_range(None, key, window, cx);
            this.flush_terminal();
            this.input_key_up(&KeyUpEvent { keystroke }, window, cx);
        })
    });
    cx.run_until_parked();
}

/// A fresh key while a finger drags resumes typing (the key reaches the
/// terminal) and ends the stream; with Keep highlight the range stays as
/// a passive highlight, without it the range goes. The lift copies nothing.
#[gpui::test]
fn a_key_during_a_drag_resumes_typing_and_ends_the_stream(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let (view, cx, wire) = connected(cx, "touch-key");
        let _ = received(&view, cx, &wire);
        view.update(cx, |this, _| this.handoff.keep_highlight_on_key = keep);
        grown(&view, cx);
        letter(&view, cx, "k");
        assert!(!owned(&view, cx), "keep {keep}: still owned");
        let kept = keep.then_some(((1, 7), (9, 8), false));
        assert_eq!(range(&view, cx), kept, "keep {keep}");
        assert_eq!(
            view.read_with(cx, |this, _| this.handoff.passive_highlight),
            keep
        );
        let before = writes(&view, cx);
        let late = cell(&view, cx, 20, 9);
        touch(cx, 20, TouchPhase::Moved, late);
        touch(cx, 20, TouchPhase::Ended, late);
        assert_eq!(range(&view, cx), kept, "keep {keep}: the lift moved it");
        assert_eq!(writes(&view, cx), before, "keep {keep}: the lift copied");
        assert_eq!(
            received(&view, cx, &wire),
            [ClientPaneInputEvent::TextCommit("k".into())],
            "keep {keep}"
        );
    }
}

/// T10: a finger selecting across rows sends the terminal nothing, no
/// wheel either; text marked in Select mode is refused and never sent;
/// after Cancel one letter arrives exactly once.
#[gpui::test]
fn selecting_sends_nothing_and_cancel_restores_typing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, "touch-t10");
    let _ = received(&view, cx, &wire);
    select_on(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.input_port.focus.focus(window, cx);
            this.replace_and_mark_text_in_range(None, "か", None, window, cx);
        })
    });
    // Select mode refuses the mark (input.rs, `is_selecting`).
    let marked = view.read_with(cx, |this, _| this.terminal.input.composition.marked.clone());
    assert_eq!(marked, None, "Select mode took a composition");
    let start = cell(&view, cx, 1, 3);
    let path: Vec<_> = (4..=12).map(|row| cell(&view, cx, 2, row)).collect();
    ready(&view, cx);
    touch(cx, 22, TouchPhase::Started, start);
    assert!(owned(&view, cx));
    for at in &path {
        touch(cx, 22, TouchPhase::Moved, *at);
    }
    let lift = cell(&view, cx, 2, 12);
    touch(cx, 22, TouchPhase::Ended, lift);
    assert_eq!(range(&view, cx), Some(((1, 3), (2, 12), false)));
    assert_eq!(received(&view, cx, &wire), [], "selection reached the peer");
    cx.update(|window, cx| view.update(cx, |this, cx| this.cancel_selection(window, cx)));
    letter(&view, cx, "a");
    assert_eq!(
        received(&view, cx, &wire),
        [ClientPaneInputEvent::TextCommit("a".into())],
        "after Cancel"
    );
}
