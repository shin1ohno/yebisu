//! The size interface text is drawn at: the design's points, times the
//! interface text setting, times an app zoom below 100%.
//!
//! Smaller text keeps its boxes and lines; larger text takes taller lines, and
//! rows of a fixed height grow with it (`interface_scale`, `line`).
//!
//! Interface text stops at 11 pt, the smallest size the rail allows (D10);
//! text already that small keeps its size, and so do icons drawn as text.
use gpui::{FontWeight, Hsla, Pixels, Styled, TextRun, Window, px, relative};
use std::{cell::Cell, f32::consts::GOLDEN_RATIO};

/// The smallest interface text.
const MINIMUM: f32 = super::style::text::SMALL;

thread_local! {
    /// The app has one window. Its root sets this before it builds a frame,
    /// so views without a `Context` can read it.
    static FACTOR: Cell<f32> = const { Cell::new(1.0) };
    /// The interface text setting against the design's size.
    static INTERFACE: Cell<f32> = const { Cell::new(1.0) };
}

/// Sets the zoom's factor, at most 1, for the frame about to be built.
pub(crate) fn set_factor(factor: f32) {
    FACTOR.set(factor);
}

/// Sets the interface text setting for the frame about to be built.
pub(crate) fn set_interface_scale(scale: f32) {
    INTERFACE.set(scale);
}

/// How much larger than designed text can be, for boxes that hold it; at
/// least 1.
pub(crate) fn interface_scale() -> f32 {
    INTERFACE.get().max(1.0)
}

/// A fixed line height that grows with larger text.
pub(crate) fn line(points: f32) -> Pixels {
    px(points * interface_scale())
}

fn factor() -> f32 {
    FACTOR.get() * INTERFACE.get()
}

fn scaled(points: f32, factor: f32) -> f32 {
    if factor > 1.0 {
        points * factor
    } else {
        (points * factor).max(MINIMUM).min(points)
    }
}

/// The size in this frame of interface text that is `points` at 100%.
pub(crate) fn drawn(points: f32) -> Pixels {
    px(scaled(points, factor()))
}

/// How wide `label` draws on one line of interface body text, rounded up to a
/// whole point as text layout does.
pub(crate) fn text_width(label: &str, weight: FontWeight, window: &Window) -> f32 {
    let mut font = window.text_style().font();
    font.weight = weight;
    let run = TextRun {
        len: label.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        // A device names itself; one line has no line break.
        label.replace('\n', " ").into(),
        drawn(super::style::text::BASE),
        &[run],
        None,
    );
    f32::from(line.width).ceil()
}

pub(crate) trait TextPoints: Styled {
    /// Text of `points` at 100% on a line at least as high as at 100%. Where a parent
    /// sets the line height, use `text_size(drawn(points))`.
    fn text_points(self, points: f32) -> Self {
        let size = drawn(points);
        let text = self.text_size(size);
        if factor() < 1.0 {
            // Also for text that keeps its size: it would inherit the taller
            // line of shrunk text around it.
            text.line_height(relative(GOLDEN_RATIO * points / f32::from(size)))
        } else {
            text
        }
    }

    /// An icon drawn as text, the same at every zoom.
    fn icon_points(self, points: f32) -> Self {
        self.text_size(px(points))
            .line_height(relative(GOLDEN_RATIO))
    }
}

impl<T: Styled> TextPoints for T {}

#[cfg(test)]
#[path = "text_size_tests.rs"]
mod tests;
