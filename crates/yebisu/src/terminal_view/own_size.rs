//! A tab that keeps the size it has on the computer is drawn smaller until
//! all of it shows. Painting, the caret, the input method's rectangles and
//! touches keep one geometry, the drawn one; only the size this iPad would
//! ask for is measured with the font at its own size.
use super::TerminalView;
use crate::input_geometry::{InputGeometry, PanePlacement};
use gpui::{Bounds, Font, Hsla, Pixels, Size, TextRun, Window, px};

/// The steps a font size is drawn at, so that dragging a window edge does not
/// shape every glyph anew for each point.
const STEP: f32 = 0.25;
/// The least font size drawn.
const LEAST: f32 = 1.;

/// How the terminal on the screen is scaled.
#[derive(Clone, Debug, Default)]
pub(crate) struct OwnSize {
    /// The cell at the font's own size, for a tab that is drawn smaller.
    cell: Option<(f32, f32)>,
    /// The font and size `measured` belongs to.
    font: Option<(Font, f32)>,
    measured: f32,
}

impl OwnSize {
    fn cell_width(&mut self, face: &Font, size: f32, window: &Window) -> f32 {
        if self
            .font
            .as_ref()
            .is_some_and(|(known, at)| known == face && *at == size)
        {
            return self.measured;
        }
        let run = TextRun {
            len: 1,
            font: face.clone(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line("M".into(), px(size), &[run], None);
        self.measured = f32::from(line.width);
        self.font = Some((face.clone(), size));
        self.measured
    }
}

impl TerminalView {
    /// The cell this iPad sizes a terminal by: the drawn one, or the one at
    /// the font's own size while the tab is drawn smaller.
    pub(crate) fn own_cell(&self) -> (f32, f32) {
        self.own_size
            .cell
            .unwrap_or((self.geometry.cell_width, self.geometry.cell_height))
    }

    /// The drawn grid with the cell this iPad sizes a terminal by.
    pub(super) fn own_geometry(&self) -> InputGeometry {
        match (self.own_size.cell, self.canvas_bounds) {
            (Some((width, height)), Some(bounds)) => {
                InputGeometry::with_margin(bounds, width, height, self.margin)
            }
            _ => self.geometry,
        }
    }

    /// The font size and line height to draw the terminal with in `bounds`:
    /// `font` as set, or smaller where a tab keeps the computer's size.
    pub(super) fn drawn_font(
        &mut self,
        bounds: Bounds<Pixels>,
        (size, line): (f32, f32),
        face: &Font,
        window: &Window,
    ) -> (f32, f32) {
        self.own_size.cell = None;
        let Some((_, surface)) = self.coherent_frame() else {
            return (size, line);
        };
        if !self.core_mode || !self.live.watching || size <= LEAST {
            return (size, line);
        }
        // Wider or narrower as the owner chose, as the painter draws it.
        let cell = self.own_size.cell_width(face, size, window) * self.font.options().cell_width;
        let (cols, rows) = (
            f32::from(surface.frame.width.max(1)),
            f32::from(surface.frame.height.max(1)),
        );
        // Lines between panes are drawn in cells and points, so the room
        // depends a little on the scale: once more with the first answer.
        let mut scale = 1_f32;
        for _ in 0..2 {
            let geometry =
                InputGeometry::with_margin(bounds, cell * scale, line * scale, self.margin);
            let panes = geometry.framed_panes(&surface);
            let room = self.room(geometry, &panes);
            let fit =
                (f32::from(room.width) / (cols * cell)).min(f32::from(room.height) / (rows * line));
            scale = scale.min(fit);
        }
        if scale >= 1. {
            return (size, line);
        }
        let drawn = ((size * scale / STEP).floor() * STEP).max(LEAST);
        self.own_size.cell = Some((cell, line));
        (drawn, line * drawn / size)
    }

    /// The room for the frame at `geometry`.
    fn room(&mut self, geometry: InputGeometry, panes: &[PanePlacement<'_>]) -> Size<Pixels> {
        let drawn = std::mem::replace(&mut self.geometry, geometry);
        let room = self.viewport_size(panes);
        self.geometry = drawn;
        room
    }

    /// The room and the cell this iPad asks a size for.
    pub(super) fn own_room(
        &mut self,
        bounds: Bounds<Pixels>,
        drawn: Size<Pixels>,
    ) -> (Size<Pixels>, (f32, f32)) {
        let cell = self.own_cell();
        if self.own_size.cell.is_none() {
            return (drawn, cell);
        }
        let Some((_, surface)) = self.coherent_frame() else {
            return (drawn, cell);
        };
        let geometry = InputGeometry::with_margin(bounds, cell.0, cell.1, self.margin);
        let panes = geometry.framed_panes(&surface);
        (self.room(geometry, &panes), cell)
    }
}
