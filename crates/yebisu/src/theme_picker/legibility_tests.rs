//! Whether a one-line field's text can be read, from the painted scene. The
//! painter underlines the text in its ink, so that line shows the ink's colour
//! and place.
use crate::theme::Theme;
use gpui::{Bounds, Hsla, Pixels, Rgba, VisualTestContext, point};

/// WCAG's lowest contrast for text of this size.
pub(crate) const READABLE: f32 = 4.5;

/// A palette whose text cannot be seen: the checks must refuse it.
pub(crate) fn black_on_black() -> Theme {
    Theme {
        background: 0x000000,
        foreground: 0x000000,
        ..Theme::default()
    }
}

fn contrast(a: Hsla, b: Hsla) -> f32 {
    fn luminance(color: Hsla) -> f32 {
        let color = Rgba::from(color);
        let channel = |value: f32| {
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The contrast of the text drawn in the field at `selector` with what is
/// painted directly behind it.
#[track_caller]
pub(crate) fn field_contrast(cx: &mut VisualTestContext, selector: &'static str) -> f32 {
    let field: Bounds<Pixels> = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"));
    cx.update(|window, _| {
        let field = field.scale(window.scale_factor());
        let line = window.scale_factor();
        let quads = window.painted_quads();
        let (at, ink) = quads
            .iter()
            .enumerate()
            .find(|(_, quad)| {
                field.contains(&quad.bounds.origin)
                    && (quad.bounds.size.height.as_f32() - line).abs() < 0.6
                    && quad.bounds.size.width.as_f32() > 10. * line
            })
            .unwrap_or_else(|| panic!("{selector} draws no text"));
        // Four lines above the underline is the middle of the text.
        let middle = point(
            ink.bounds.center().x,
            ink.bounds.origin.y - ink.bounds.size.height * 4.,
        );
        let ground = quads[..at]
            .iter()
            .rev()
            .find(|quad| quad.bounds.contains(&middle) && !quad.background.is_transparent())
            .and_then(|quad| quad.background.as_solid())
            .unwrap_or_else(|| panic!("nothing is painted behind {selector}"));
        let ink = ink
            .background
            .as_solid()
            .unwrap_or_else(|| panic!("{selector} has no solid ink"));
        contrast(ink, ground)
    })
}
