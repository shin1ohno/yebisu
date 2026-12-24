#![cfg(any())] // PORTING: not adapted to the input port yet
//! T11: the card's placement, size, touch targets and QA wiring, and the
//! touch help line, through real GPUI layout.
use super::{
    tap::target,
    touch::{card, connected, hold, lift, show, tap_button},
};
use crate::{
    shell::style::metric,
    terminal_links::menu::{CARD_HEIGHT, CARD_WIDTH, card_origin, card_width},
};
use gpui::{Bounds, TestAppContext, VisualTestContext, point, px, size};

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<gpui::Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

#[test]
fn the_card_goes_below_the_press_when_it_fits() {
    let canvas = bounds(100., 50., 800., 600.);
    let (x, y) = card_origin((400., 100.), 20., canvas, (CARD_WIDTH, CARD_HEIGHT));
    assert_eq!(y, 120., "below the pressed row");
    assert_eq!(x, 400. - CARD_WIDTH / 2.);
}

#[test]
fn the_card_goes_above_the_press_near_the_bottom() {
    let canvas = bounds(0., 0., 800., 600.);
    let (_, y) = card_origin((400., 560.), 20., canvas, (CARD_WIDTH, CARD_HEIGHT));
    assert_eq!(y, 560. - 20. - CARD_HEIGHT, "above the pressed row");
    assert!(y + CARD_HEIGHT <= 540., "its buttons lie over the finger");
}

#[test]
fn the_card_is_clamped_inside_the_terminal() {
    let canvas = bounds(10., 10., 400., 200.);
    for press in [(0., 0.), (400., 100.), (1000., 1000.)] {
        let width = card_width(400.);
        let (x, y) = card_origin(press, 20., canvas, (width, CARD_HEIGHT));
        assert!(x >= 10. + metric::SMALL_INSET, "{press:?}: left {x}");
        assert!(
            x + width <= 410. - metric::SMALL_INSET,
            "{press:?}: right {x}"
        );
        assert!(y >= 10. + metric::SMALL_INSET, "{press:?}: top {y}");
    }
    assert!(card_width(300.) <= 300. - 2. * metric::SMALL_INSET);
    assert!(card_width(100.) >= metric::TOUCH * 3., "three buttons fit");
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<gpui::Pixels> {
    cx.run_until_parked();
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not drawn"))
}

/// The card inside the terminal canvas, three 44 pt buttons, no change to
/// the terminal's layout, and the target and label disclosed.
#[gpui::test]
fn t11_the_card_fits_the_terminal_and_reserves_no_layout(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let before = view.update(cx, |this, _| this.terminal.canvas_bounds);
    show(&view, cx, "osc8");
    let canvas = view
        .update(cx, |this, _| this.terminal.canvas_bounds)
        .unwrap_or_else(|| panic!("canvas"));
    assert_eq!(Some(canvas), before, "the card moved the terminal");
    let shown = drawn(cx, "url-card");
    assert!(
        canvas.contains(&shown.origin) && canvas.contains(&shown.bottom_right()),
        "card {shown:?} outside {canvas:?}"
    );
    for button in ["url-card-open", "url-card-copy-paste", "url-card-cancel"] {
        let b = drawn(cx, button);
        assert!(b.size.height >= px(metric::TOUCH), "{button} {b:?}");
        assert!(b.size.width >= px(metric::TOUCH), "{button} {b:?}");
    }
    drawn(cx, "url-card-target");
    drawn(cx, "url-card-label");
    // The press point is not under the Open button.
    let at = target(&view, cx, "osc8");
    assert!(
        !drawn(cx, "url-card-open").contains(&at),
        "Open under the finger"
    );
}

/// A narrow, short terminal keeps the card and its buttons inside.
#[gpui::test]
fn t11_a_narrow_terminal_keeps_the_card_inside(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.simulate_resize(size(px(520.), px(700.)));
    cx.run_until_parked();
    let at = target(&view, cx, "plain");
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_some(), "no card");
    let canvas = view
        .update(cx, |this, _| this.terminal.canvas_bounds)
        .unwrap_or_else(|| panic!("canvas"));
    for element in ["url-card", "url-card-open", "url-card-cancel"] {
        let b = drawn(cx, element);
        assert!(
            canvas.contains(&b.origin) && b.right() <= canvas.right(),
            "{element} {b:?} outside {canvas:?}"
        );
    }
    tap_button(cx, "url-card-cancel");
}

/// The Command Palette names the touch gesture without a keyboard.
#[gpui::test]
fn t11_the_help_line_shows_without_a_hardware_keyboard(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.shell.fit.hardware_keyboard = false;
            assert!(this.toggle_palette(window, cx).is_ok());
        });
    });
    drawn(cx, "palette-touch-hint");
}
