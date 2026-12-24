//! Issue 403: the check that a text field's selected text stays readable.
use super::style::color;
use crate::upstream::contrast::ratio;
use gpui::{
    Bounds, Entity, EntityInputHandler, Pixels, Point, Rgba, VisualTestContext, Window, px,
};

/// The colour under the glyphs at `at`: every quad there, in paint order.
fn behind(at: Point<Pixels>, window: &Window) -> u32 {
    let at = at.scale(window.scale_factor());
    let mix = |under: f32, over: f32, alpha: f32| under * (1. - alpha) + over * alpha;
    let mut under = gpui::rgb(0);
    for quad in window.painted_quads() {
        let Some(fill) = quad.background.as_solid() else {
            continue;
        };
        if quad.bounds.contains(&at) && quad.content_mask.bounds.contains(&at) {
            let over = Rgba::from(fill);
            under.r = mix(under.r, over.r, over.a);
            under.g = mix(under.g, over.g, over.a);
            under.b = mix(under.b, over.b, over.a);
        }
    }
    let byte = |value: f32| (value * 255.).round() as u32;
    (byte(under.r) << 16) | (byte(under.g) << 8) | byte(under.b)
}

/// Selects all of `text`, already in the focused `field`, and reads the
/// background behind it before and after.
#[track_caller]
pub(crate) fn assert_selection_is_readable<T: EntityInputHandler>(
    name: &str,
    field: &Entity<T>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let background = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let drawn: Bounds<Pixels> = field
                .update(cx, |field, cx| {
                    field.bounds_for_range(0..text.len(), Bounds::default(), window, cx)
                })
                .unwrap_or_else(|| panic!("{name} drew no text"));
            assert!(drawn.size.width > px(1.), "{name}");
            behind(drawn.center(), window)
        })
    };
    let plain = background(cx);
    // The Host field selects through UIKit only, the port field by key only.
    cx.simulate_keystrokes("cmd-a");
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_selected_text_range(0..text.len(), window, cx);
            cx.notify();
        })
    });
    let selected = background(cx);
    assert_ne!(selected, plain, "{name} shows no selection");
    let contrast = ratio(color::TEXT, selected);
    assert!(
        contrast >= 4.5,
        "{name}: text on {selected:06x} is {contrast:.2} to 1"
    );
}
