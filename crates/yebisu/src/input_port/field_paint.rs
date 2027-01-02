//! What a text field last drew, in the coordinates its candidate window and
//! its taps use.
use crate::{
    input_geometry::nearest_index,
    shell::style::{color, text},
};
use gpui::{
    App, Bounds, Pixels, Point, ShapedLine, TextAlign, TextRun, UnderlineStyle, Window, fill,
    point, px, rgb, rgba, size,
};
use std::ops::Range;
use yebisu_input::Document;

/// The accent, thin enough to read the selected text over it.
const SELECTION: u32 = (color::ACCENT << 8) | 0x55;

#[derive(Clone, Debug)]
pub(super) struct FieldPaint {
    line: ShapedLine,
    /// The text the line stands for; empty while it shows the placeholder.
    text: String,
    /// The bytes of the line that are not in `text`: the accent of a dead
    /// key, drawn at the caret until the next key takes it.
    accent: Range<usize>,
    bounds: Bounds<Pixels>,
    /// Where the caret is, or the end of the selection.
    caret: Bounds<Pixels>,
}

/// How a field looks, from the surface it is in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub(crate) placeholder: &'static str,
    pub(crate) size: f32,
    /// The caret's distance from the field's top and bottom edges.
    pub(crate) caret_inset: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            placeholder: "",
            size: text::BASE,
            caret_inset: 9.,
        }
    }
}

impl FieldPaint {
    /// Draws `document` in `bounds`. With the cursor it shows the caret or
    /// the selection, beside the placeholder while it is empty, and scrolls
    /// to keep the caret in view. Marked text is underlined, and so is
    /// `with`, the accent of a dead key, at the caret.
    #[expect(clippy::too_many_arguments, reason = "one drawing, called once")]
    pub(super) fn paint(
        document: &Document,
        with: &str,
        look: Look,
        placeholder: &str,
        cursor: bool,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let selected = document.selected();
        let empty = document.is_empty() && with.is_empty();
        let at = document.byte(selected.end);
        let accent = at..at + with.len();
        let (label, ink) = if empty {
            (placeholder.to_owned(), color::MUTED)
        } else {
            let mut label = document.text().to_owned();
            label.insert_str(at, with);
            (label, color::TEXT)
        };
        let run = |len: usize, marked: bool| TextRun {
            len,
            font: window.text_style().font(),
            color: rgb(ink).into(),
            background_color: None,
            underline: marked.then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(rgb(ink).into()),
                wavy: false,
            }),
            strikethrough: None,
        };
        // UIKit marks nothing while an accent waits.
        let marked = document.marked().filter(|_| !empty).unwrap_or(0..0);
        let (start, end) = if accent.is_empty() {
            (document.byte(marked.start), document.byte(marked.end))
        } else {
            (accent.start, accent.end)
        };
        let runs: Vec<TextRun> = [
            (start, false),
            (end - start, true),
            (label.len() - end, false),
        ]
        .into_iter()
        .filter(|(len, _)| *len > 0)
        .map(|(len, marked)| run(len, marked))
        .collect();
        let line = window.text_system().shape_line(
            label.into(),
            crate::shell::text_size::drawn(look.size),
            &runs,
            None,
        );
        let x = |byte: usize| {
            if empty {
                px(0.)
            } else {
                line.x_for_index(byte)
            }
        };
        // The caret is behind the accent.
        let from = if selected.is_empty() {
            accent.end
        } else {
            document.byte(selected.start)
        };
        let (from, to) = (x(from), x(accent.end));
        let scrolled = if cursor {
            (to + px(1.) - bounds.size.width).max(px(0.))
        } else {
            px(0.)
        };
        let drawn = Bounds::new(bounds.origin - point(scrolled, px(0.)), bounds.size);
        if cursor {
            let (width, ink) = if from == to {
                (px(1.), rgb(color::ACCENT))
            } else {
                ((to - from).abs(), rgba(SELECTION))
            };
            let caret = Bounds::new(
                point(
                    drawn.left() + from.min(to),
                    bounds.top() + px(look.caret_inset),
                ),
                size(width, bounds.size.height - px(2. * look.caret_inset)),
            );
            window.paint_quad(fill(caret, ink));
        }
        if let Err(error) = line.paint(
            drawn.origin,
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        ) {
            tracing::warn!(%error, category = "glyph_paint", "field text paint failed");
        }
        Self {
            line,
            text: document.text().to_owned(),
            accent,
            bounds: drawn,
            caret: Bounds::new(
                drawn.origin + point(to, px(0.)),
                size(px(1.), bounds.size.height),
            ),
        }
    }

    pub(super) fn caret(&self) -> Bounds<Pixels> {
        self.caret
    }

    pub(super) fn bounds(&self) -> Option<Bounds<Pixels>> {
        Some(self.bounds)
    }

    /// Where the UTF-16 `range` is drawn; `None` once `document` changed
    /// since: the next frame answers.
    pub(super) fn bounds_for_range(
        &self,
        document: &Document,
        range: Range<usize>,
    ) -> Option<Bounds<Pixels>> {
        if self.text != document.text() {
            return None;
        }
        let x = |offset| {
            if self.text.is_empty() {
                return px(0.);
            }
            let byte = document.byte(offset);
            let behind = byte > self.accent.start;
            let shift = if behind { self.accent.len() } else { 0 };
            self.line.x_for_index(byte + shift)
        };
        let (start, end) = (x(range.start), x(range.end.max(range.start)));
        Some(Bounds::new(
            self.bounds.origin + point(start, px(0.)),
            size((end - start).max(px(1.)), self.bounds.size.height),
        ))
    }

    /// The UTF-16 offset drawn nearest to `at`.
    pub(super) fn index_for_point(&self, document: &Document, at: Point<Pixels>) -> Option<usize> {
        if self.text != document.text() {
            return None;
        }
        if self.text.is_empty() {
            return Some(0);
        }
        let mut index = nearest_index(&self.line, at.x - self.bounds.left());
        if index > self.accent.start {
            index = index
                .saturating_sub(self.accent.len())
                .max(self.accent.start);
        }
        Some(self.text.get(..index)?.encode_utf16().count())
    }
    /// The text the last frame drew, placeholder included.
    #[cfg(test)]
    pub(super) fn drawn(&self) -> &str {
        self.line.text.as_ref()
    }
}
