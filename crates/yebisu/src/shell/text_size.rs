//! Text sizes below 100% app zoom: boxes keep their size, only text shrinks.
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
}

/// Sets the factor, at most 1, for the frame about to be built.
pub(crate) fn set_factor(factor: f32) {
    FACTOR.set(factor);
}

fn shrunk(points: f32, factor: f32) -> f32 {
    (points * factor).max(MINIMUM).min(points)
}

/// The size in this frame of interface text that is `points` at 100%.
pub(crate) fn drawn(points: f32) -> Pixels {
    px(shrunk(points, FACTOR.get()))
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
    /// Text of `points` at 100% on a line as high as at 100%. Where a parent
    /// sets the line height, use `text_size(drawn(points))`.
    fn text_points(self, points: f32) -> Self {
        let size = drawn(points);
        let text = self.text_size(size);
        if FACTOR.get() < 1.0 {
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
