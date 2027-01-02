//! A terminal's screen drawn small, with the terminal's own painter at one
//! font size for the whole sheet, so its glyphs are shaped once.
use crate::{
    settings::terminal_look::TerminalLook,
    terminal_painter::{FaceOptions, Ground, TerminalPainter},
    theme::Theme,
};
use gpui::{AnyElement, Bounds, ContentMask, Font, Pixels, canvas, point, prelude::*, px};
use sheprd_client::protocol::{CellData, FrameData, SurfaceRect};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// The height of a line against its font size.
const LINE: f32 = 1.2;
/// The width of a cell against its font size, until one was measured.
const CELL: f32 = 0.6;
/// The least font size: smaller text says nothing, so a screen that does
/// not fit at it is cut.
const LEAST: f32 = 3.;

/// The cells of one terminal.
#[derive(Clone, Debug)]
pub(super) struct Screen(Arc<FrameData>);

impl Screen {
    pub(super) fn whole(frame: Arc<FrameData>) -> Self {
        Self(frame)
    }

    /// The cells of one pane of a frame that holds several.
    pub(super) fn part(frame: &FrameData, rect: SurfaceRect) -> Self {
        let columns = rect.width.min(frame.width.saturating_sub(rect.x));
        let rows = rect.height.min(frame.height.saturating_sub(rect.y));
        let blank = CellData {
            symbol: " ".into(),
            fg: 0,
            bg: 0,
            modifier: 0,
            skip: false,
            hyperlink: None,
        };
        let mut cells = Vec::with_capacity(usize::from(columns) * usize::from(rows));
        for row in 0..rows {
            let start = usize::from(rect.y + row) * usize::from(frame.width) + usize::from(rect.x);
            for column in 0..usize::from(columns) {
                let cell = frame.cells.get(start + column).unwrap_or(&blank);
                cells.push(CellData {
                    hyperlink: None,
                    ..cell.clone()
                });
            }
        }
        Self(Arc::new(FrameData {
            width: columns,
            height: rows,
            cells,
            cursor: None,
            hyperlinks: Vec::new(),
            graphics: Vec::new(),
        }))
    }

    /// The largest font size, in quarter points, at which the whole screen
    /// fits in `(w, h)` points, between `LEAST` and `most`.
    pub(super) fn fit(&self, (w, h): (f32, f32), cell: Option<f32>, most: f32) -> f32 {
        let across = f32::from(self.0.width.max(1)) * cell.unwrap_or(CELL);
        let down = f32::from(self.0.height.max(1)) * LINE;
        let size = (w / across).min(h / down);
        ((size * 4.).floor() / 4.).clamp(LEAST, most.max(LEAST))
    }
}

/// How every screen of the sheet is drawn.
#[derive(Clone)]
pub(super) struct Look {
    pub(super) painter: Rc<RefCell<TerminalPainter>>,
    pub(super) face: Font,
    pub(super) options: FaceOptions,
    pub(super) theme: Theme,
    /// Settings › Display, with its hidden text: a screen others see shows
    /// none here either.
    pub(super) chosen: TerminalLook,
    pub(super) size: f32,
}

/// Draws `screen` in its place. A screen higher than the place shows its
/// last lines, where a terminal's news is.
pub(super) fn live(screen: Screen, look: Look) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, cx| {
            let line = look.size * LINE;
            let face = look.face;
            let mut painter = look.painter.borrow_mut();
            painter.set_appearance(look.size, line, look.theme);
            painter.set_face_options(look.options);
            // The screen as the computer has it: its cursor neither blinks nor
            // turns hollow, whatever has the keys here.
            painter.set_look(look.chosen, true);
            painter.set_cursor_active(true);
            let cell = painter.cell_width(&face, window, cx);
            let over = f32::from(screen.0.height) * line - f32::from(bounds.size.height);
            let origin = bounds.origin - point(px(0.), px(over.max(0.)));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                painter.paint_frame(
                    &screen.0,
                    origin,
                    None,
                    Ground::Opaque,
                    cell,
                    &face,
                    &[],
                    &[],
                    None,
                    None,
                    window,
                    cx,
                );
            });
        },
    )
    .size_full()
    .into_any_element()
}
