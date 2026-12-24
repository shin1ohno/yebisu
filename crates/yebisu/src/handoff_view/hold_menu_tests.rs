#![cfg(any())] // PORTING: not adapted to the input port yet
//! HS-5 and HS-6 (SH1-758): after touch and hold, then drag, the range has
//! one menu, the edit bar with yebisu's items, placed where iPadOS puts its
//! edit menu. On the owner's iPad the lift also showed the iPadOS menu
//! (Copy, Paste) beside the bar at the terminal's top: two menus at once.
//! Raw `TouchEvent`s go through GPUI's real recognizer, as in HS-1
//! (`hold_selection_tests.rs`, whose fixtures these share).
//!
//! NC: `LiftNativeMenu` shows the iPadOS menu at the lift again, and
//! `EditBarAtTop` draws the bar during the drag and keeps it at the
//! terminal's top; each row fails with the restored behavior.
use super::{
    hold_selection_tests::{Row, hold, lift, moved, terminal},
    touch_selection_fixture::*,
};
use crate::{
    app::Smoke,
    hosts::mutants::{self, Mutant},
    shell::edit_bar::place::SELECTION_GAP,
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px};

/// The edit bar's buttons by their debug selectors, in its order.
pub(super) const ITEMS: [&str; 5] = [
    "edit-bar-copy",
    "edit-bar-copy-one-line",
    "edit-bar-paste",
    "edit-bar-paste-image",
    "edit-bar-cancel",
];

pub(super) fn redraw(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// Hold on (1, `row`), drag through (5, `row`) to (12, `row`) and lift.
/// Returns whether the bar was drawn while the finger dragged.
fn hold_drag_lift(view: &Entity<Smoke>, cx: &mut VisualTestContext, row: u16) -> bool {
    let held = cell(view, cx, 1, row);
    let middle = cell(view, cx, 5, row);
    let end = cell(view, cx, 12, row);
    hold(cx, held);
    moved(cx, middle);
    redraw(view, cx);
    let during = cx.debug_bounds("edit-bar").is_some();
    moved(cx, end);
    lift(cx, end);
    redraw(view, cx);
    during
}

/// HS-5: no menu while the finger drags; the lift presents no iPadOS edit
/// menu (only the hold's own was presented, and it went when the range
/// started) and draws the edit bar with all of yebisu's items.
fn one_menu(cx: &mut TestAppContext, drag_select: bool) -> Row {
    let host = if drag_select {
        "hold-menu-drag"
    } else {
        "hold-menu-select"
    };
    let (view, cx, menus, _wire) = terminal(cx, host, drag_select);
    let during = hold_drag_lift(&view, cx, 7);
    let bar = cx.debug_bounds("edit-bar").is_some();
    let items = ITEMS
        .into_iter()
        .filter(|&item| cx.debug_bounds(item).is_some())
        .count();
    let presented = menus.borrow().presented.len();
    let seen = (during, bar, items, presented);
    if seen != (false, true, ITEMS.len(), 1) {
        return Err(format!("one menu: {seen:?}"));
    }
    let (up, dismissed) = (
        view.read_with(cx, |this, _| this.edit_menu.ticket.is_some()),
        menus.borrow().dismissed,
    );
    if up || dismissed != 1 {
        return Err(format!("the hold's menu is still up: {up} {dismissed}"));
    }
    if range(&view, cx) != Some(((1, 7), (12, 7), false)) {
        return Err(format!("range {:?}", range(&view, cx)));
    }
    Ok(())
}

#[gpui::test]
fn hs_5_the_lift_shows_only_the_edit_bar_with_start_select(cx: &mut TestAppContext) {
    assert_eq!(one_menu(cx, false), Ok(()));
}

#[gpui::test]
fn hs_5_the_lift_shows_only_the_edit_bar_with_start_drag(cx: &mut TestAppContext) {
    assert_eq!(one_menu(cx, true), Ok(()));
}

#[gpui::test]
fn hs_5_nc_the_ipados_menu_at_the_lift_is_a_second_menu(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::LiftNativeMenu, || one_menu(cx, true)),
        Err("one menu: (false, true, 5, 2)".into())
    );
}

#[gpui::test]
fn hs_5_nc_the_bar_drawn_during_the_drag_is_a_menu_too_early(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EditBarAtTop, || one_menu(cx, true)),
        Err("one menu: (true, true, 5, 1)".into())
    );
}

/// Which side of `target` the bar is on: just above it or just below it,
/// a gap for the menu's arrow away, or elsewhere.
pub(super) fn side(bar: Bounds<Pixels>, target: Bounds<Pixels>) -> &'static str {
    // GPUI rounds the anchored position to whole points.
    let near = |gap: Pixels| gap >= px(0.) && gap <= px(SELECTION_GAP + 1.);
    if near(target.top() - bar.bottom()) {
        "above"
    } else if near(bar.top() - target.bottom()) {
        "below"
    } else {
        "elsewhere"
    }
}

/// HS-6: after the lift on `row` the bar is on `want`'s side of the range,
/// over it horizontally and inside the terminal.
fn placed(cx: &mut TestAppContext, row: u16, want: &str) -> Row {
    let host = format!("hold-menu-place-{row}");
    let (view, cx, _menus, _wire) = terminal(cx, &host, true);
    hold_drag_lift(&view, cx, row);
    let bar = cx
        .debug_bounds("edit-bar")
        .ok_or_else(|| format!("row {row}: no edit bar"))?;
    let (target, canvas) = view
        .read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref()?;
            let geometry = &this.terminal.geometry;
            let first = geometry.cell_bounds(surface, (1, row))?;
            let last = geometry.cell_bounds(surface, (12, row))?;
            Some((first.union(&last), this.terminal.canvas_bounds?))
        })
        .ok_or_else(|| format!("row {row}: the range is not drawn"))?;
    let found = side(bar, target);
    if found != want {
        return Err(format!("row {row}: bar {found}"));
    }
    let over = bar.left() < target.right() && target.left() < bar.right();
    if !over {
        return Err(format!(
            "row {row}: bar {bar:?} beside the range {target:?}"
        ));
    }
    if bar.left() < canvas.left()
        || bar.right() > canvas.right()
        || bar.top() < canvas.top()
        || bar.bottom() > canvas.bottom()
    {
        return Err(format!(
            "row {row}: bar {bar:?} outside the terminal {canvas:?}"
        ));
    }
    Ok(())
}

#[gpui::test]
fn hs_6_the_bar_goes_above_the_range_when_there_is_room(cx: &mut TestAppContext) {
    assert_eq!(placed(cx, 7, "above"), Ok(()));
}

#[gpui::test]
fn hs_6_the_bar_goes_below_a_range_on_the_first_row(cx: &mut TestAppContext) {
    assert_eq!(placed(cx, 0, "below"), Ok(()));
}

#[gpui::test]
fn hs_6_nc_the_bar_at_the_terminal_top_is_away_from_the_range(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EditBarAtTop, || placed(cx, 7, "above")),
        Err("row 7: bar elsewhere".into())
    );
}
