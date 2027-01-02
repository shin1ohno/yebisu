//! How the Add host sheet draws the Host and Name fields: text or
//! placeholder, selection and caret, and the same coordinates for the IME.
use crate::{
    input::Input,
    shell::style::{color, text},
};
use gpui::{
    App, Bounds, Pixels, Point, ShapedLine, TextAlign, TextRun, Window, fill, point, px, rgb, size,
};
use std::ops::Range;

/// The caret's distance from the field's top and bottom edges.
const CARET_INSET: f32 = 9.;

/// A field's border: the accent while it takes text, else an edge lighter
/// than the read-only key block's.
pub(super) const fn border(active: bool) -> u32 {
    if active { color::ACCENT } else { color::SLATE }
}

#[derive(Clone, Debug)]
struct Painted {
    line: ShapedLine,
    /// The text the line stands for; empty while it shows the placeholder.
    text: String,
    bounds: Bounds<Pixels>,
    /// The field itself, which clips a line scrolled to its end.
    #[cfg(any(test, feature = "device-check"))]
    field: Bounds<Pixels>,
}

/// What a field last drew.
#[derive(Clone, Debug, Default)]
pub(crate) struct FieldPaint(Option<Painted>);

impl FieldPaint {
    /// Draws `input` in `bounds`. An active field shows its caret, beside the
    /// placeholder while it is empty, and scrolls to keep the caret visible.
    pub(super) fn paint(
        input: &Input,
        placeholder: &'static str,
        active: bool,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let (label, ink) = if input.text.is_empty() {
            (placeholder.to_owned(), color::MUTED)
        } else {
            (input.text.clone(), color::TEXT)
        };
        let run = TextRun {
            len: label.len(),
            font: window.text_style().font(),
            color: rgb(ink).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            label.into(),
            crate::shell::text_size::drawn(text::BASE),
            &[run],
            None,
        );
        let start = line.x_for_index(input.byte(input.selected.start));
        let end = line.x_for_index(input.byte(input.selected.end));
        let offset = if active {
            (end + px(1.) - bounds.size.width).max(px(0.))
        } else {
            px(0.)
        };
        let text_bounds = Bounds::new(bounds.origin - point(offset, px(0.)), bounds.size);
        if active {
            let caret = Bounds::new(
                point(
                    text_bounds.left() + start.min(end),
                    bounds.top() + px(CARET_INSET),
                ),
                size(
                    (end - start).abs().max(px(1.)),
                    bounds.size.height - px(2. * CARET_INSET),
                ),
            );
            window.paint_quad(fill(caret, rgb(color::ACCENT)));
        }
        let _ = line.paint(
            text_bounds.origin,
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
        Self(Some(Painted {
            line,
            text: input.text.clone(),
            bounds: text_bounds,
            #[cfg(any(test, feature = "device-check"))]
            field: bounds,
        }))
    }

    /// The drawn line, unless `input` changed since: the next frame answers.
    fn current(&self, input: &Input) -> Option<&Painted> {
        self.0.as_ref().filter(|painted| painted.text == input.text)
    }

    /// Where the UTF-16 `range` is drawn.
    pub(crate) fn bounds_for_range(
        &self,
        input: &Input,
        range: Range<usize>,
    ) -> Option<Bounds<Pixels>> {
        let painted = self.current(input)?;
        let start = painted.line.x_for_index(input.byte(range.start));
        let end = painted
            .line
            .x_for_index(input.byte(range.end.max(range.start)));
        Some(Bounds::new(
            painted.bounds.origin + point(start.min(end), px(0.)),
            size((end - start).abs().max(px(1.)), painted.bounds.size.height),
        ))
    }

    /// The line of the last frame, for the device session.
    #[cfg(any(test, feature = "device-check"))]
    pub(crate) fn drawn_line(&self) -> Option<crate::device_check::recorder::Drawn> {
        let painted = self.0.as_ref()?;
        Some(crate::device_check::recorder::Drawn::line(
            &painted.text,
            &painted.line,
            painted.bounds.origin,
            painted.bounds.size.height,
            Some(painted.field),
        ))
    }

    /// The UTF-16 index drawn nearest to `point`.
    pub(crate) fn index_for_point(&self, input: &Input, point: Point<Pixels>) -> Option<usize> {
        let painted = self.current(input)?;
        if painted.text.is_empty() {
            return Some(0);
        }
        let index = painted
            .line
            .closest_index_for_x(point.x - painted.bounds.left());
        Some(painted.text.get(..index)?.encode_utf16().count())
    }

    /// The text the last frame drew, placeholder included.
    #[cfg(test)]
    fn drawn(&self) -> Option<&str> {
        Some(self.0.as_ref()?.line.text.as_ref())
    }
}

#[cfg(test)]
#[path = "field_paint_tests.rs"]
mod tests;
