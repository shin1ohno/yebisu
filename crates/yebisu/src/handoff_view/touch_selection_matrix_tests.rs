#![cfg(any())] // PORTING: not adapted to the input port yet
//! The rest of the plan's T5-T9 matrix: emoji and combining marks, a
//! smooth-scroll slide and a host switch under an owned finger, the real
//! Jump to bottom button over the terminal, and a double tap outside
//! Select mode.
use super::touch_selection_fixture::*;
use crate::app::Smoke;
use gpui::{Entity, TestAppContext, TouchPhase, VisualTestContext};
use sheprd_client::protocol::{CellData, PaneSurfaceScrollMetrics, SurfaceRect};
use std::sync::Arc;

/// Shows `edit`ed copies of the drawn and the mailbox surface.
fn reshape(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut sheprd_client::protocol::PaneSurfaceFrame),
) {
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        edit(&mut surface);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
    });
    cx.run_until_parked();
}

/// T9: row 9 holds e + U+0301 in one cell, ✈ + U+FE0F over two cells (its
/// second empty, as Herdr 1 patch rows send it) and X. A drag over them,
/// either way, copies whole graphemes.
#[gpui::test]
fn emoji_and_combining_marks_select_whole(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t9-emoji");
    reshape(&view, cx, |surface| {
        let width = usize::from(surface.frame.width);
        let cell = |symbol: &str| CellData {
            symbol: symbol.into(),
            fg: 0,
            bg: 0,
            modifier: 0,
            skip: false,
            hyperlink: None,
        };
        for (column, symbol) in [(1, "e\u{301}"), (2, "\u{2708}\u{fe0f}"), (3, ""), (4, "X")] {
            surface.frame.cells[9 * width + column] = cell(symbol);
        }
    });
    for (from, to) in [(1, 4), (4, 1), (3, 3)] {
        select_on(&view, cx);
        let start = cell(&view, cx, from, 9);
        let lift = cell(&view, cx, to, 9);
        drag(&view, cx, 50, start, &[lift]);
        let expected = if from == to {
            "\u{2708}\u{fe0f}"
        } else {
            "e\u{301}\u{2708}\u{fe0f}X"
        };
        assert_eq!(
            selected(&view, cx).as_deref(),
            Some(expected),
            "{from}..{to}"
        );
        view.update(cx, |this, cx| this.copy_selection(cx));
        assert_eq!(clipboard(cx).as_deref(), Some(expected), "{from}..{to}");
        view.update(cx, |this, _| this.end_selection());
    }
}

/// A drag in Select mode from (1, 7), grown to (9, 8) and still down.
fn grown(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    select_on(view, cx);
    let start = cell(view, cx, 1, 7);
    let next = cell(view, cx, 9, 8);
    ready(view, cx);
    touch(cx, 51, TouchPhase::Started, start);
    touch(cx, 51, TouchPhase::Moved, next);
    assert_eq!(range(view, cx), Some(((1, 7), (9, 8), true)));
}

/// The stream ended: the rest of the contact, at `at` (a point measured
/// before the change), neither revives nor copies the range.
fn dropped(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    at: gpui::Point<gpui::Pixels>,
    name: &str,
) {
    let before = writes(view, cx);
    touch(cx, 51, TouchPhase::Moved, at);
    assert!(!owned(view, cx), "{name}: still owned");
    assert_eq!(range(view, cx), None, "{name}: range kept");
    touch(cx, 51, TouchPhase::Ended, at);
    assert_eq!(range(view, cx), None, "{name}: lift revived it");
    assert_eq!(writes(view, cx), before, "{name}: copied");
}

/// T7, T9: a pane that starts sliding between rows under the finger (same
/// frame, same grid, a new slide) moves the cells, so the stream ends.
#[gpui::test]
fn a_slide_under_the_finger_drops_the_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t7-slide");
    grown(&view, cx);
    let at = cell(&view, cx, 14, 9);
    view.update(cx, |this, _| {
        let rect = SurfaceRect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        this.terminal.geometry.slide = Some((rect, 0.5));
    });
    dropped(&view, cx, at, "slide");
}

/// T7: switching host under the finger ends the stream.
#[gpui::test]
fn a_host_switch_drops_the_stream(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t7-host");
    grown(&view, cx);
    let at = cell(&view, cx, 14, 9);
    view.update(cx, |this, _| this.select_host("touch-t7-other-host"));
    dropped(&view, cx, at, "host switch");
}

/// T6: the real Jump to bottom button, a front layer over a pane scrolled
/// back, keeps its touch in Select mode and still takes its tap; a touch
/// beside it selects.
#[gpui::test]
fn the_jump_button_keeps_its_touch_in_select_mode(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t6-jump");
    reshape(&view, cx, |surface| {
        surface.panes[0].scroll = Some(PaneSurfaceScrollMetrics {
            offset_from_bottom: 120,
            max_offset_from_bottom: 500,
            viewport_rows: 24,
        });
    });
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let Some(button) = cx.debug_bounds("terminal-jump-bottom-0") else {
        panic!("the Jump to bottom button is not drawn");
    };
    let on = button.center();
    assert!(
        view.read_with(cx, |this, _| this.terminal.geometry.contains(on)),
        "the button must lie over the grid"
    );
    select_on(&view, cx);
    ready(&view, cx);
    touch(cx, 52, TouchPhase::Started, on);
    assert!(!owned(&view, cx), "the button's touch was claimed");
    touch(cx, 52, TouchPhase::Ended, on);
    cx.run_until_parked();
    assert_eq!(range(&view, cx), None, "the button's tap selected");
    let beside = cell(&view, cx, 10, 5);
    ready(&view, cx);
    touch(cx, 53, TouchPhase::Started, beside);
    assert!(owned(&view, cx), "positive control beside the button");
    touch(cx, 53, TouchPhase::Cancelled, beside);
}

/// T5: outside Select mode two quick taps stay a double click: a pointer
/// style selection starts, no finger owns it, and Select stays off.
#[gpui::test]
fn a_double_tap_outside_select_mode_is_unchanged(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "touch-t5-double");
    view.update(cx, |this, _| this.handoff.drag_select = false);
    let at = cell(&view, cx, 10, 5);
    for _ in 0..2 {
        ready(&view, cx);
        touch(cx, 54, TouchPhase::Started, at);
        assert!(!owned(&view, cx), "a tap was claimed");
        touch(cx, 54, TouchPhase::Ended, at);
    }
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(!this.handoff.select_mode, "the taps turned Select on");
        assert!(!this.handoff.passive_highlight, "the double tap is no tap");
    });
    assert_eq!(range(&view, cx), Some(((10, 5), (10, 5), false)));
}
