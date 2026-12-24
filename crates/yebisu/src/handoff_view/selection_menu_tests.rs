#![cfg(any())] // PORTING: not adapted to the input port yet
//! HS-7 (SH1-758): a long press or a secondary click on an existing
//! selection shows one menu, the edit bar with yebisu's items, moved from
//! the terminal's top to the selection, where iPadOS puts its edit menu.
//! On the owner's iPad the iPadOS menu (Copy, Paste) showed there beside
//! the bar at the terminal's top: two menus at once. The range is set as
//! the QA Select control sets it, then raw `TouchEvent`s (GPUI's real
//! long-press recognizer) or a secondary button press reach the terminal.
//!
//! NC: `SelectionNativeMenu` presents the iPadOS menu again and leaves the
//! bar at the terminal's top; each row fails with that behavior.
use super::{
    hold_menu_tests::{ITEMS, redraw, side},
    hold_selection_tests::{Row, hold, lift, terminal},
    touch_selection_fixture::*,
};
use crate::{
    app::Smoke,
    handoff::Selection,
    hosts::mutants::{self, Mutant},
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use std::sync::Arc;

/// Columns 1-12 of row 7: "ANSI palette" (`hold_selection_tests.rs`).
const RANGE: ((u16, u16), (u16, u16)) = ((1, 7), (12, 7));

#[derive(Clone, Copy)]
enum Press {
    /// A finger held past GPUI's long-press delay, then lifted in place.
    Long,
    /// The pointer's secondary button.
    Secondary,
}

/// The range selected and drawn: typing is paused and the edit bar shows.
fn select(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        if let Some(surface) = &this.terminal.live.surface {
            this.handoff.selection = Some(Selection {
                frame: Arc::new(surface.frame.clone()),
                anchor: RANGE.0,
                end: RANGE.1,
                dragging: false,
            });
        }
        cx.notify();
    });
    cx.run_until_parked();
}

/// Which side of the range the drawn bar is on (`hold_menu_tests::side`).
fn bar_side(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Result<&'static str, String> {
    let bar = cx.debug_bounds("edit-bar").ok_or("no edit bar")?;
    let target = view
        .read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref()?;
            let geometry = &this.terminal.geometry;
            let first = geometry.cell_bounds(surface, RANGE.0)?;
            Some(first.union(&geometry.cell_bounds(surface, RANGE.1)?))
        })
        .ok_or("the range is not drawn")?;
    Ok(side(bar, target))
}

/// HS-7: with the range selected (the bar at the terminal's top), `press`
/// on cell `at` shows no iPadOS menu and moves the bar, with all five
/// items, just above the range; the range stays as it was.
fn one_menu(cx: &mut TestAppContext, press: Press, drag_select: bool, at: (u16, u16)) -> Row {
    let (view, cx, menus, _wire) = terminal(cx, "selection-menu", drag_select);
    select(&view, cx);
    let before = bar_side(&view, cx)?;
    if before != "elsewhere" {
        return Err(format!("the bar before the press: {before}"));
    }
    let point = cell(&view, cx, at.0, at.1);
    match press {
        Press::Long => {
            hold(cx, point);
            lift(cx, point);
        }
        Press::Secondary => {
            cx.simulate_mouse_down(point, MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(point, MouseButton::Right, Modifiers::default());
        }
    }
    redraw(&view, cx);
    let items = ITEMS
        .into_iter()
        .filter(|&item| cx.debug_bounds(item).is_some())
        .count();
    let seen = (menus.borrow().presented.len(), items, bar_side(&view, cx)?);
    if seen != (0, ITEMS.len(), "above") {
        return Err(format!("one menu: {seen:?}"));
    }
    let left = range(&view, cx);
    if left != Some((RANGE.0, RANGE.1, false)) {
        return Err(format!("range {left:?}"));
    }
    Ok(())
}

#[gpui::test]
fn hs_7_a_long_press_on_the_selection_moves_the_bar_there_with_start_drag(cx: &mut TestAppContext) {
    assert_eq!(one_menu(cx, Press::Long, true, (5, 7)), Ok(()));
}

#[gpui::test]
fn hs_7_a_long_press_on_the_selection_moves_the_bar_there_with_start_select(
    cx: &mut TestAppContext,
) {
    assert_eq!(one_menu(cx, Press::Long, false, (5, 7)), Ok(()));
}

#[gpui::test]
fn hs_7_a_secondary_click_moves_the_bar_to_the_selection(cx: &mut TestAppContext) {
    assert_eq!(one_menu(cx, Press::Secondary, true, (20, 12)), Ok(()));
}

#[gpui::test]
fn hs_7_nc_the_ipados_menu_on_a_long_press_is_a_second_menu(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::SelectionNativeMenu, || {
            one_menu(cx, Press::Long, true, (5, 7))
        }),
        Err(r#"one menu: (1, 5, "elsewhere")"#.into())
    );
}

#[gpui::test]
fn hs_7_nc_the_ipados_menu_on_a_secondary_click_is_a_second_menu(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::SelectionNativeMenu, || {
            one_menu(cx, Press::Secondary, true, (20, 12))
        }),
        Err(r#"one menu: (1, 5, "elsewhere")"#.into())
    );
}
