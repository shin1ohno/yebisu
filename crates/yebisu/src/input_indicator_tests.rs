use super::CursorWatch;
use gpui::{Bounds, point, px, size};

fn cell(column: f32) -> Bounds<gpui::Pixels> {
    Bounds::new(
        point(px(10.0 + 9.0 * column), px(40.0)),
        size(px(9.0), px(18.0)),
    )
}

#[test]
fn first_frame_reports() {
    let mut watch = CursorWatch::default();
    assert!(watch.moved(cell(0.0)));
}

#[test]
fn same_cell_does_not_report() {
    let mut watch = CursorWatch::default();
    assert!(watch.moved(cell(0.0)));
    assert!(
        !watch.moved(cell(0.0)),
        "a same-cell repaint reported a move"
    );
}

#[test]
fn moved_cell_reports_once() {
    let mut watch = CursorWatch::default();
    let moves: Vec<bool> = [cell(0.0), cell(1.0), cell(1.0)]
        .into_iter()
        .map(|c| watch.moved(c))
        .collect();
    assert_eq!(moves, [true, true, false]);
}

#[test]
fn returning_to_a_previous_cell_reports() {
    let mut watch = CursorWatch::default();
    assert!(watch.moved(cell(0.0)));
    assert!(watch.moved(cell(1.0)));
    assert!(watch.moved(cell(0.0)));
}

#[test]
fn reports_are_counted() {
    let mut watch = CursorWatch::default();
    assert_eq!(watch.invalidations(), 0);
    watch.reported();
    watch.reported();
    assert_eq!(watch.invalidations(), 2);
}

thread_local! {
    static REPORTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts the reports that reach GPUI (`TerminalView::notify_cursor_moved`).
pub(crate) fn observe(report: fn(&gpui::Window)) -> impl FnOnce(&gpui::Window) {
    move |window| {
        report(window);
        REPORTS.set(REPORTS.get() + 1);
    }
}

/// A connected Herdr 1 terminal (the quiet wire peer), drawn at least once.
fn connected(
    cx: &mut gpui::TestAppContext,
) -> (
    gpui::Entity<crate::app::Smoke>,
    &mut gpui::VisualTestContext,
    std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage>,
) {
    use std::time::{Duration, Instant};
    let (view, cx) = cx.add_window_view(|_, cx| crate::app::Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, wire) = crate::mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("sandbox");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.live.surface.is_some() && this.handoff.stamp.is_some()
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "terminal frame timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    (view, cx, wire)
}

fn drawn(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) -> bool {
    view.update(cx, |this, _| {
        this.terminal.canvas_bounds.is_some() && this.terminal.live.surface.is_some()
    })
}

fn invalidations(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) -> u64 {
    view.update(cx, |this, _| this.terminal.input_indicator.invalidations())
}

/// Draws the terminal again, with the surface `change` leaves.
fn redraw(
    view: &gpui::Entity<crate::app::Smoke>,
    cx: &mut gpui::VisualTestContext,
    change: impl FnOnce(&mut sheprd_client::protocol::PaneSurfaceFrame),
) {
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        change(&mut surface);
        this.terminal.live.surface = Some(std::sync::Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn repaint_without_move_does_not_invalidate(cx: &mut gpui::TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    assert!(drawn(&view, cx), "precondition: the terminal was drawn");
    let before = invalidations(&view, cx);
    redraw(&view, cx, |_| {});
    redraw(&view, cx, |_| {});
    assert_eq!(
        invalidations(&view, cx),
        before,
        "a same-cell repaint invalidated"
    );
}

#[gpui::test]
fn frame_with_moved_cursor_invalidates_once(cx: &mut gpui::TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    assert!(drawn(&view, cx), "precondition: the terminal was drawn");
    let before = invalidations(&view, cx);
    redraw(&view, cx, |surface| {
        let Some(cursor) = surface.frame.cursor.as_mut() else {
            panic!("fixture cursor");
        };
        cursor.x += 1;
    });
    assert_eq!(invalidations(&view, cx), before + 1, "a one-cell move");
    redraw(&view, cx, |_| {});
    assert_eq!(
        invalidations(&view, cx),
        before + 1,
        "the moved cell repainted"
    );
}

#[gpui::test]
fn move_while_settings_own_text_is_reported_after(cx: &mut gpui::TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    assert!(drawn(&view, cx), "precondition: the terminal was drawn");
    let before = invalidations(&view, cx);
    view.update(cx, |this, _| this.settings_modal = true);
    redraw(&view, cx, |surface| {
        let Some(cursor) = surface.frame.cursor.as_mut() else {
            panic!("fixture cursor");
        };
        cursor.x += 1;
    });
    assert_eq!(
        invalidations(&view, cx),
        before,
        "reported while bounds_for_range cannot answer"
    );
    view.update(cx, |this, _| this.settings_modal = false);
    redraw(&view, cx, |_| {});
    assert_eq!(
        invalidations(&view, cx),
        before + 1,
        "the move was not reported once text came back"
    );
}

/// What UIKit's accessibility element of the focused terminal reads for its
/// frame, checked against the cursor's cell on the drawn grid.
#[track_caller]
fn accessibility_caret(
    view: &gpui::Entity<crate::app::Smoke>,
    cx: &mut gpui::VisualTestContext,
) -> Bounds<gpui::Pixels> {
    use gpui::EntityInputHandler;
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.accepts_text_input(window, cx), "no text element");
            let selection = this
                .selected_text_range(false, window, cx)
                .unwrap_or_else(|| panic!("no caret"));
            assert_eq!(selection.range, 0..0);
            let caret = this
                .bounds_for_range(selection.range, Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("no caret rectangle"));
            let geometry = this.terminal.geometry;
            let surface = this.terminal.live.surface.as_deref();
            assert_eq!(caret, geometry.cursor(surface), "not the drawn cursor");
            let cursor = surface
                .and_then(|surface| surface.frame.cursor.as_ref())
                .unwrap_or_else(|| panic!("fixture cursor"));
            let cell = size(px(geometry.cell_width), px(geometry.cell_height));
            let at = point(
                cell.width * f32::from(cursor.x),
                cell.height * f32::from(cursor.y),
            );
            assert_eq!(caret, Bounds::new(geometry.grid.origin + at, cell));
            let scale = window.scale_factor();
            let origin = caret
                .origin
                .map(|value| window.pixel_snap(value).scale(scale));
            let ink = gpui::rgba((crate::theme::Theme::default().cursor << 8) | 0x80);
            assert!(
                window
                    .painted_quads()
                    .iter()
                    .any(|quad| quad.background == ink.into() && quad.bounds.origin == origin),
                "no cursor is painted at the caret {caret:?}"
            );
            caret
        })
    })
}

#[gpui::test]
fn issue_1802_the_accessibility_caret_is_the_cursor_cell(cx: &mut gpui::TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.update(|window, cx| {
        // The cursor of a window that is not in use is only an outline.
        window.activate_window();
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.terminal.input.fresh_gesture();
            cx.notify();
        });
    });
    cx.run_until_parked();
    let before = accessibility_caret(&view, cx);
    let reports = invalidations(&view, cx);
    redraw(&view, cx, |surface| {
        let Some(cursor) = surface.frame.cursor.as_mut() else {
            panic!("fixture cursor");
        };
        cursor.x += 5;
    });
    let after = accessibility_caret(&view, cx);
    assert_eq!(
        after.origin,
        before.origin + point(before.size.width * 5., px(0.))
    );
    assert_eq!(invalidations(&view, cx), reports + 1, "UIKit was not told");
}

/// #1752: GPUI itself is asked to report the caret, once for each move; its
/// test platform keeps no record of the caret it is given.
#[gpui::test]
fn issue_1752_every_move_of_the_cursor_reaches_the_system(cx: &mut gpui::TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    REPORTS.take();
    redraw(&view, cx, |_| {});
    assert_eq!(REPORTS.take(), 0, "a frame without a move");
    for (x, y) in [(9, 3), (9, 4), (0, 4)] {
        redraw(&view, cx, |surface| {
            let Some(cursor) = surface.frame.cursor.as_mut() else {
                panic!("fixture cursor");
            };
            (cursor.x, cursor.y) = (x, y);
        });
        assert_eq!(REPORTS.take(), 1, "the system was not told of ({x}, {y})");
    }
}

/// #1487: Japanese typed on the last row. The rectangle the candidate window
/// has to keep clear of is the whole drawn row of the composition, down to
/// the grid's end. Where iPadOS puts the window is a device check.
#[gpui::test]
fn issue_1487_the_candidate_rectangle_is_the_whole_last_row(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (view, cx, _wire) = connected(cx);
    let mut last = 0;
    redraw(&view, cx, |surface| {
        last = surface.frame.height - 1;
        let Some(cursor) = surface.frame.cursor.as_mut() else {
            panic!("fixture cursor");
        };
        (cursor.x, cursor.y) = (4, last);
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.terminal.input.fresh_gesture();
            this.replace_and_mark_text_in_range(None, "にほんご", Some(0..4), window, cx);
            let geometry = this.terminal.geometry;
            let cell = size(px(geometry.cell_width), px(geometry.cell_height));
            let row = Bounds::new(
                geometry.grid.origin + point(cell.width * 4., cell.height * f32::from(last)),
                size(cell.width * 8., cell.height),
            );
            let bounds = this
                .bounds_for_range(0..4, Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("no candidate rectangle"));
            let near = |a: gpui::Pixels, b: gpui::Pixels| f32::from(a - b).abs() < 0.01;
            assert!(
                near(bounds.top(), row.top()) && near(bounds.bottom(), row.bottom()),
                "{bounds:?} is not the row {row:?}"
            );
            assert!(
                near(bounds.left(), row.left()) && near(bounds.right(), row.right()),
                "{bounds:?} does not cover the text {row:?}"
            );
        });
    });
}
