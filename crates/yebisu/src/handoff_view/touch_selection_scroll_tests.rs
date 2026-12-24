#![cfg(any())] // PORTING: not adapted to the input port yet
//! T4, T5: outside Select mode a finger keeps today's meanings (pan
//! scrolls, a tap types, a stationary hold opens the edit menu) with
//! either Start setting, also after a Select drag and Cancel; a contact
//! that catches a fling stops it; in Select mode a hold selects one cell
//! and presents no menu.
use super::touch_selection_fixture::*;
use crate::{
    app::Smoke,
    edit_menu::{Availability, MenuPresenter, MenuToken},
};
use gpui::{
    AnyWindowHandle, Context, DispatchPhase, Entity, IntoElement, Pixels, Point, Render,
    ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, Window, canvas, div, point,
    prelude::*, px,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

/// A slow six-row pan down, as terminal_wheel_tests' T3 drives it, that
/// stops before it lifts.
fn pan(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: u64, start: Point<Pixels>) {
    let row = view.read_with(cx, |this, _| this.terminal.geometry.cell_height);
    ready(view, cx);
    touch(cx, id, TouchPhase::Started, start);
    for step in 1..=6 {
        std::thread::sleep(Duration::from_millis(8));
        ready(view, cx);
        touch(
            cx,
            id,
            TouchPhase::Moved,
            start + point(px(0.), px(step as f32 * row)),
        );
    }
    // Held still past GPUI's stopped gap (40 ms), so the lift starts no
    // coast that a later contact would catch.
    std::thread::sleep(Duration::from_millis(80));
    ready(view, cx);
    touch(
        cx,
        id,
        TouchPhase::Ended,
        start + point(px(0.), px(6. * row)),
    );
    cx.run_until_parked();
}

/// Draws until the wheel's slide has come to rest.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.read_with(cx, |this, _| this.terminal.geometry.slide.is_some()) {
        assert!(Instant::now() < deadline, "the slide never came to rest");
        std::thread::sleep(Duration::from_millis(20));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

/// T4: in both densities, Select off, with Start: Drag and with Start:
/// Select, a pan scrolls and selects nothing; Select on, the same pan
/// selects and scrolls nothing; after Cancel it scrolls again.
#[gpui::test]
fn pans_scroll_outside_select_mode_and_again_after_cancel(cx: &mut TestAppContext) {
    for compact in [false, true] {
        let (view, cx, wire) = connected(cx, "touch-t4");
        view.update(cx, |this, cx| {
            this.terminal.compact = compact;
            cx.notify();
        });
        cx.run_until_parked();
        ready(&view, cx);
        let start = cell(&view, cx, 10, 4);
        let _ = received(&view, cx, &wire);
        for drag_select in [true, false] {
            view.update(cx, |this, _| this.handoff.drag_select = drag_select);
            pan(&view, cx, 30, start);
            let lines = wheel_lines(&received(&view, cx, &wire));
            let case = format!("compact {compact}, Start: Drag {drag_select}");
            assert!(lines >= 4, "{case}: scrolled {lines}");
            assert_eq!(range(&view, cx), None, "{case}: selected");
        }
        // A pan leaves the pane sliding between rows; the slide moves the
        // cells under the finger, which ends a touch stream (T7). Let it rest.
        settle(&view, cx);
        select_on(&view, cx);
        pan(&view, cx, 31, start);
        assert_eq!(
            range(&view, cx),
            Some(((10, 4), (10, 10), false)),
            "compact {compact}"
        );
        assert_eq!(
            wheel_lines(&received(&view, cx, &wire)),
            0,
            "compact {compact}: Select scrolled"
        );
        cx.update(|window, cx| view.update(cx, |this, cx| this.cancel_selection(window, cx)));
        pan(&view, cx, 32, start);
        let lines = wheel_lines(&received(&view, cx, &wire));
        assert!(
            lines >= 4,
            "compact {compact}: after Cancel scrolled {lines}"
        );
        assert_eq!(
            range(&view, cx),
            None,
            "compact {compact}: after Cancel selected"
        );
    }
}

/// Records the phase of every scroll event GPUI dispatches, in the
/// capture phase, so the terminal's `stop_propagation` hides none
/// (terminal_wheel_tests/coast.rs).
struct Spy {
    view: Entity<Smoke>,
    phases: Rc<RefCell<Vec<TouchPhase>>>,
}
impl Render for Spy {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let phases = self.phases.clone();
        div().relative().size_full().child(self.view.clone()).child(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &ScrollEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture {
                            phases.borrow_mut().push(event.touch_phase);
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        )
    }
}

/// Waits on the CPU: a sleep on a loaded machine can last far longer.
fn spin(time: Duration) {
    let until = Instant::now() + time;
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

/// T4: a contact that catches a fling stops it and is no selection, even
/// with Select on; the next fresh contact selects. GPUI measures the
/// fling on the wall clock, so a stalled swipe that starts no coast is
/// retried, as coast.rs does; a landing with no coast is claimed, which
/// shows Select was on.
#[gpui::test]
fn a_touch_that_catches_a_fling_stops_it_and_the_next_selects(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t4-fling");
    let start = cell(&view, cx, 10, 4);
    let row = view.read_with(cx, |this, _| this.terminal.geometry.cell_height);
    let phases = Rc::new(RefCell::new(Vec::new()));
    cx.update(|window, cx| {
        let (view, phases) = (view.clone(), phases.clone());
        window.replace_root(cx, move |_, _| Spy { view, phases });
    });
    cx.run_until_parked();
    let taps = view.read_with(cx, |this, _| this.taps);
    let mut caught = false;
    for attempt in 0..20u64 {
        let id = 330 + 3 * attempt;
        ready(&view, cx);
        touch(cx, id, TouchPhase::Started, start);
        for step in 1..=4 {
            spin(Duration::from_millis(4));
            touch(
                cx,
                id,
                TouchPhase::Moved,
                start + point(px(0.), px(step as f32 * 2. * row)),
            );
        }
        touch(
            cx,
            id,
            TouchPhase::Ended,
            start + point(px(0.), px(8. * row)),
        );
        view.update(cx, |this, _| this.toggle_selection());
        phases.borrow_mut().clear();
        ready(&view, cx);
        touch(cx, id + 1, TouchPhase::Started, start);
        caught = *phases.borrow() == [TouchPhase::Ended, TouchPhase::Started];
        if caught {
            assert!(!owned(&view, cx), "the catching contact was claimed");
            touch(cx, id + 1, TouchPhase::Ended, start);
            cx.run_until_parked();
            assert_eq!(range(&view, cx), None, "the catching contact selected");
            assert_eq!(view.read_with(cx, |this, _| this.taps), taps, "it tapped");
            ready(&view, cx);
            touch(cx, id + 2, TouchPhase::Started, start);
            assert!(owned(&view, cx), "the next contact was not claimed");
            touch(cx, id + 2, TouchPhase::Cancelled, start);
            break;
        }
        assert!(
            owned(&view, cx),
            "attempt {attempt}: neither caught nor claimed"
        );
        touch(cx, id + 1, TouchPhase::Cancelled, start);
        view.update(cx, |this, _| this.end_selection());
    }
    if caught {
        eprintln!("fling: a landing caught a live coast");
    } else {
        eprintln!("fling: SKIP, every swipe stalled before its lift");
    }
}

#[derive(Default)]
struct Menus {
    presented: usize,
    dismissed: usize,
}
struct Recorder(Rc<RefCell<Menus>>);
impl MenuPresenter for Recorder {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        let mut menus = self.0.borrow_mut();
        menus.presented += 1;
        Some(MenuToken::Recorded(menus.presented as u64))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {
        self.0.borrow_mut().dismissed += 1;
    }
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

fn hold(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: u64, at: Point<Pixels>) {
    ready(view, cx);
    touch(cx, id, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
    touch(cx, id, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// T5: Select off, a tap leaves the passive one-cell highlight and a hold
/// presents the edit menu; Select on, a hold selects one cell and
/// presents nothing; Select off again, a hold presents the menu.
#[gpui::test]
fn taps_and_holds_keep_their_meanings_by_mode(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t5");
    let menus = Rc::new(RefCell::new(Menus::default()));
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Recorder(menus.clone()));
    });
    let at = cell(&view, cx, 10, 5);
    ready(&view, cx);
    touch(cx, 40, TouchPhase::Started, at);
    touch(cx, 40, TouchPhase::Ended, at);
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(this.handoff.passive_highlight, "a tap's passive highlight");
        assert!(!this.handoff.select_mode);
    });
    assert_eq!(range(&view, cx), Some(((10, 5), (10, 5), false)));
    hold(&view, cx, 41, at);
    assert_eq!(menus.borrow().presented, 1, "Select off: the hold's menu");
    select_on(&view, cx);
    assert_eq!(menus.borrow().dismissed, 0, "Select on dismissed the menu");
    hold(&view, cx, 42, at);
    assert_eq!(menus.borrow().dismissed, 1, "the open menu stayed up");
    assert_eq!(
        menus.borrow().presented,
        1,
        "Select on: a menu was presented"
    );
    assert_eq!(range(&view, cx), Some(((10, 5), (10, 5), false)));
    assert!(!owned(&view, cx));
    view.update(cx, |this, _| this.toggle_selection());
    hold(&view, cx, 43, at);
    assert_eq!(menus.borrow().presented, 2, "Select off again: no menu");
}
