//! The text of an uncommitted composition, and of the one-line fields drawn
//! the same way, as it is drawn.
use super::{TerminalPainter, byte_index, composition_origin};
use crate::shell::style::{color, tint};
use gpui::{Bounds, Font, Pixels, Rgba, Window, fill, point, rgb};
use std::{borrow::Cow, ops::Range};

/// `text` with every control character and line separator drawn as a space.
/// Voice input and some IMEs mark text that holds line breaks, which GPUI's
/// single-line shaper refuses. Each space has the UTF-8 and UTF-16 length of
/// what it replaces, so offsets into the shaped line are offsets into `text`.
/// Only the drawing changes: the committed text keeps its line breaks.
pub(super) fn drawn(text: &str) -> Cow<'_, str> {
    if !text.contains(breaks_line) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|c| match c {
                c if !breaks_line(c) => c,
                c if c.len_utf8() == 1 => ' ',
                c if c.len_utf8() == 2 => '\u{a0}',
                _ => '\u{2002}',
            })
            .collect(),
    )
}

fn breaks_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

impl TerminalPainter {
    /// The caret of a one-line text field drawn by `paint_composition`, or
    /// its selected range (`selected`, in UTF-16) as the terminal tints one,
    /// from the coordinates the IME is given. A range scrolled off the
    /// field's left edge is cut there.
    pub(crate) fn paint_field_selection(
        &self,
        text: &str,
        selected: Range<usize>,
        cursor: Bounds<Pixels>,
        field: Bounds<Pixels>,
        font: &Font,
        window: &mut Window,
    ) {
        if selected.is_empty() {
            let caret = self.composition_bounds(
                text,
                selected.end..selected.end,
                cursor,
                field,
                font,
                window,
            );
            window.paint_quad(fill(caret, rgb(color::TEXT)));
            return;
        }
        let line = self.shape(font, 0, &drawn(text), window);
        let origin = composition_origin(cursor.origin, line.width, field);
        let x = |utf16| origin.x + line.x_for_index(byte_index(text, utf16));
        let range = Bounds::from_corners(
            point(x(selected.start), origin.y),
            point(x(selected.end), origin.y + cursor.size.height),
        );
        window.paint_quad(fill(range.intersect(&field), Rgba::from(tint::SELECTION)));
    }
}
