//! Whether a one-line field's text can be read, from the painted scene. The
//! painter underlines the text in its ink, so that line shows the text's place;
//! the ink is the colour the glyphs themselves were given.
use crate::theme::Theme;
use gpui::{Bounds, Hsla, Pixels, Point, Rgba, VisualTestContext, point};
use std::{cell::RefCell, collections::VecDeque};

/// The painter's latest runs of glyphs: where each began, and its ink.
const LATEST: usize = 256;

thread_local! {
    static GLYPHS: RefCell<VecDeque<(Point<Pixels>, Rgba)>> = const { RefCell::new(VecDeque::new()) };
}

/// Called by the painter with what it gives the window.
pub(crate) fn glyphs_painted(origin: Point<Pixels>, ink: Rgba) {
    GLYPHS.with_borrow_mut(|glyphs| {
        if glyphs.len() == LATEST {
            glyphs.pop_front();
        }
        glyphs.push_back((origin, ink));
    });
}

/// The ink of the latest glyphs that began inside `area`.
pub(crate) fn glyph_ink(area: Bounds<Pixels>) -> Option<Rgba> {
    GLYPHS.with_borrow(|glyphs| {
        let mut latest = glyphs.iter().rev();
        latest
            .find(|(origin, _)| area.contains(origin))
            .map(|(_, ink)| *ink)
    })
}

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
    let ink = glyph_ink(field).unwrap_or_else(|| panic!("{selector} draws no glyphs"));
    cx.update(|window, _| {
        let field = field.scale(window.scale_factor());
        let point_high = window.scale_factor();
        let quads = window.painted_quads();
        let (at, line) = quads
            .iter()
            .enumerate()
            .find(|(_, quad)| {
                field.contains(&quad.bounds.origin)
                    && (quad.bounds.size.height.as_f32() - point_high).abs() < 0.6
                    && quad.bounds.size.width.as_f32() > 10. * point_high
            })
            .unwrap_or_else(|| panic!("{selector} draws no text"));
        // Four lines above the underline is the middle of the text.
        let middle = point(
            line.bounds.center().x,
            line.bounds.origin.y - line.bounds.size.height * 4.,
        );
        let ground = quads[..at]
            .iter()
            .rev()
            .find(|quad| quad.bounds.contains(&middle) && !quad.background.is_transparent())
            .and_then(|quad| quad.background.as_solid())
            .unwrap_or_else(|| panic!("nothing is painted behind {selector}"));
        contrast(ink.into(), ground)
    })
}
