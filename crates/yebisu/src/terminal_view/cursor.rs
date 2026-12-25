//! The terminal cursor: filled while keys reach the terminal, and a hollow
//! cell while they go elsewhere, as terminals show an inactive cursor.
use super::TerminalPainter;
use crate::terminal::cursor_offset;
use gpui::{BorderStyle, Bounds, Pixels, Point, Window, fill, outline, point, px, rgb, rgba, size};
use sheprd_client::protocol::CursorState;

const FILL_ALPHA: u32 = 0x80;

impl TerminalPainter {
    /// Whether keys reach the terminal: its window is the active one and the
    /// terminal holds that window's focus.
    pub(crate) fn set_cursor_active(&mut self, active: bool) {
        self.cursor_active = active;
    }

    /// Draws `cursor` in its own cell, where the IME anchors its candidates.
    pub(super) fn paint_cursor(
        &self,
        cursor: &CursorState,
        origin: Point<Pixels>,
        cell_width: f32,
        window: &mut Window,
    ) {
        let position = origin + cursor_offset(cursor, cell_width, self.cell_height);
        let cell = size(px(cell_width), px(self.cell_height));
        if !self.cursor_active {
            window.paint_quad(outline(
                Bounds::new(position, cell),
                rgb(self.theme.cursor),
                BorderStyle::default(),
            ));
            return;
        }
        let (offset, dimensions) = match cursor.shape {
            3 | 4 => (
                point(px(0.), px(self.cell_height - 2.)),
                size(px(cell_width), px(2.)),
            ),
            5 | 6 => (point(px(0.), px(0.)), size(px(2.), px(self.cell_height))),
            _ => (point(px(0.), px(0.)), cell),
        };
        window.paint_quad(fill(
            Bounds::new(position + offset, dimensions),
            rgba((self.theme.cursor << 8) | FILL_ALPHA),
        ));
    }
}
