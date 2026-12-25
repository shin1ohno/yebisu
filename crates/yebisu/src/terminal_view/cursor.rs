//! The terminal cursor: filled while keys reach the terminal, and a hollow
//! cell while they go elsewhere, as terminals show an inactive cursor.
use super::TerminalPainter;
use crate::settings::terminal_look::{CursorStyle, TerminalLook};
use crate::terminal::cursor_offset;
use gpui::{BorderStyle, Bounds, Pixels, Point, Window, fill, outline, point, px, rgb, rgba, size};
use sheprd_client::protocol::CursorState;

const FILL_ALPHA: u32 = 0x80;

/// What Settings › Display chose, and whether a blink has the cursor off now.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Look {
    chosen: TerminalLook,
    unlit: bool,
}

impl Look {
    pub(super) fn text_hidden(self) -> bool {
        self.chosen.text_hidden
    }
}

impl TerminalPainter {
    /// Whether keys reach the terminal: its window is the active one and the
    /// terminal holds that window's focus.
    pub(crate) fn set_cursor_active(&mut self, active: bool) {
        self.cursor_active = active;
    }

    /// Called for each window frame. `lit` is false in the dark half of a
    /// blink (`cursor_blink.rs`).
    pub(crate) fn set_look(&mut self, chosen: TerminalLook, lit: bool) {
        self.look = Look {
            chosen,
            unlit: !lit,
        };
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
        if self.look.unlit {
            return;
        }
        // A program that chose none gets the person's.
        let style = match (cursor.shape, self.look.chosen.cursor) {
            (3 | 4, _) | (0, CursorStyle::Underline) => CursorStyle::Underline,
            (5 | 6, _) | (0, CursorStyle::Bar) => CursorStyle::Bar,
            _ => CursorStyle::Block,
        };
        let (offset, dimensions) = match style {
            CursorStyle::Underline => (
                point(px(0.), px(self.cell_height - 2.)),
                size(px(cell_width), px(2.)),
            ),
            CursorStyle::Bar => (point(px(0.), px(0.)), size(px(2.), px(self.cell_height))),
            CursorStyle::Block => (point(px(0.), px(0.)), cell),
        };
        window.paint_quad(fill(
            Bounds::new(position + offset, dimensions),
            rgba((self.theme.cursor << 8) | FILL_ALPHA),
        ));
    }
}
