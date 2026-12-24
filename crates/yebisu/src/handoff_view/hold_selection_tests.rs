#![cfg(any())] // PORTING: not adapted to the input port yet
//! HS-1 to HS-3: touch and hold, then drag selects terminal text with a
//! finger, outside Select mode and with no keyboard, in both Start modes;
//! a hold that stays on its cell keeps the edit menu and selects nothing.
//! The menu the range gets at the lift is HS-5 and HS-6
//! (`hold_menu_tests.rs`), which share these fixtures.
//! Raw `TouchEvent`s go through GPUI's real recognizer and its long-press
//! timer. NC: `NoHoldSelection` restores the hold that only opened the
//! menu, and the rows fail with no range.
//!
//! Row 7 of `mock_peer::surface` is "ANSI palette and truecolour" from
//! column 1 (touch_selection_tests.rs), so columns 1-12 are "ANSI palette".
use super::touch_selection_fixture::*;
use crate::{
    app::Smoke,
    edit_menu::{Availability, MenuPresenter, MenuToken},
    hosts::mutants::{self, Mutant},
};
use gpui::{
    AnyWindowHandle, Entity, Pixels, Point, TestAppContext, TouchPhase, VisualTestContext, point,
    px,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

pub(super) type Row = Result<(), String>;

const FINGER: u64 = 70;

/// The iPadOS edit menus shown, each with whether Copy was offered, and
/// the dismissals.
#[derive(Default)]
pub(super) struct Menus {
    published: Option<Availability>,
    pub(super) presented: Vec<bool>,
    pub(super) dismissed: usize,
}
struct Recorder(Rc<RefCell<Menus>>);
impl MenuPresenter for Recorder {
    fn publish(&mut self, _: AnyWindowHandle, availability: Option<Availability>) {
        self.0.borrow_mut().published = availability;
    }
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        let mut menus = self.0.borrow_mut();
        let copy = menus.published.is_some_and(|a| a.copy);
        menus.presented.push(copy);
        Some(MenuToken::Recorded(menus.presented.len() as u64))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {
        self.0.borrow_mut().dismissed += 1;
    }
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

/// A connected terminal with Select off, the given Start mode and a
/// recording edit menu. Keep the wire: dropping it ends the peer.
pub(super) fn terminal<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    drag_select: bool,
) -> (
    Entity<Smoke>,
    &'a mut VisualTestContext,
    Rc<RefCell<Menus>>,
    Wire,
) {
    let (view, cx, wire) = connected(cx, host);
    let menus = Rc::new(RefCell::new(Menus::default()));
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Recorder(menus.clone()));
        this.handoff.drag_select = drag_select;
    });
    ready(&view, cx);
    (view, cx, menus, wire)
}

/// A finger down at `at`, held past GPUI's long-press delay.
pub(super) fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, FINGER, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
}

pub(super) fn moved(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, FINGER, TouchPhase::Moved, at);
    cx.run_until_parked();
}

pub(super) fn lift(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, FINGER, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// HS-1: hold on (1, 7), drag through (5, 7) to (12, 7), lift. The range
/// follows the finger before the lift, the hold's menu goes when the range
/// starts, and the lift shows no iPadOS edit menu: the edit bar, with Copy,
/// is the range's one menu (HS-5).
fn hold_then_drag(cx: &mut TestAppContext, drag_select: bool) -> Row {
    let host = if drag_select {
        "hold-drag"
    } else {
        "hold-select"
    };
    let (view, cx, menus, _wire) = terminal(cx, host, drag_select);
    let held = cell(&view, cx, 1, 7);
    let middle = cell(&view, cx, 5, 7);
    let end = cell(&view, cx, 12, 7);
    hold(cx, held);
    let shown = menus.borrow().presented.len();
    moved(cx, middle);
    let growing = range(&view, cx);
    let dismissed = menus.borrow().dismissed;
    moved(cx, end);
    lift(cx, end);
    let done = range(&view, cx);
    let text = selected(&view, cx);
    let lift_menu = menus.borrow().presented.get(1).copied();
    let seen = (shown, growing, dismissed, done, text, lift_menu);
    let expected = (
        1,
        Some(((1, 7), (5, 7), true)),
        1,
        Some(((1, 7), (12, 7), false)),
        Some("ANSI palette".to_owned()),
        None,
    );
    if seen == expected {
        Ok(())
    } else {
        Err(format!("hold then drag: {seen:?}"))
    }
}

#[gpui::test]
fn hs_1_hold_then_drag_selects_with_start_select(cx: &mut TestAppContext) {
    assert_eq!(hold_then_drag(cx, false), Ok(()));
}

#[gpui::test]
fn hs_1_hold_then_drag_selects_with_start_drag(cx: &mut TestAppContext) {
    assert_eq!(hold_then_drag(cx, true), Ok(()));
}

#[gpui::test]
fn hs_1_nc_a_hold_that_only_opens_the_menu_selects_nothing(cx: &mut TestAppContext) {
    for drag_select in [false, true] {
        assert_eq!(
            mutants::with(Mutant::NoHoldSelection, || hold_then_drag(cx, drag_select)),
            Err("hold then drag: (1, None, 0, None, None, None)".into()),
            "drag_select {drag_select}"
        );
    }
}

/// HS-2: a hold that trembles within the touch slop keeps its menu and
/// selects nothing (SH1-152 item 3).
#[gpui::test]
fn hs_2_a_hold_on_its_own_cell_keeps_the_menu(cx: &mut TestAppContext) {
    let (view, cx, menus, _wire) = terminal(cx, "hold-still", true);
    let held = cell(&view, cx, 10, 5);
    hold(cx, held);
    moved(cx, held + point(px(3.), px(0.)));
    moved(cx, held + point(px(0.), px(2.)));
    lift(cx, held + point(px(0.), px(2.)));
    assert_eq!(range(&view, cx), None, "a still hold selected");
    assert_eq!(menus.borrow().presented, [false], "the hold's menu");
    assert_eq!(menus.borrow().dismissed, 0, "the hold's menu went");
    view.read_with(cx, |this, _| {
        assert_eq!(this.handoff.hold, None, "the lift left the hold");
    });
}

/// HS-3: the range is a pointer selection. Output elsewhere in the frame
/// during the drag keeps it (a Select-mode drag is dropped there), and a
/// Cancelled contact drops it, copies nothing and leaves input unblocked.
#[gpui::test]
fn hs_3_output_elsewhere_keeps_the_range_and_cancel_drops_it(cx: &mut TestAppContext) {
    let (view, cx, _menus, _wire) = terminal(cx, "hold-output", true);
    let held = cell(&view, cx, 1, 7);
    let middle = cell(&view, cx, 5, 7);
    let end = cell(&view, cx, 8, 7);
    hold(cx, held);
    moved(cx, middle);
    // New output on row 0, outside the range, with the same stamp.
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
    });
    moved(cx, end);
    assert_eq!(
        range(&view, cx),
        Some(((1, 7), (8, 7), true)),
        "output elsewhere dropped the range"
    );
    let before = writes(&view, cx);
    touch(cx, FINGER, TouchPhase::Cancelled, end);
    cx.run_until_parked();
    assert_eq!(range(&view, cx), None, "Cancelled kept the range");
    assert_eq!(writes(&view, cx), before, "Cancelled copied");
    view.read_with(cx, |this, _| {
        assert_eq!(this.handoff.hold, None);
        assert!(!this.handoff.is_selecting(), "input stays blocked");
    });
}
