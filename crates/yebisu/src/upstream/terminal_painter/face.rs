// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal_painter.rs at 398c132a06723a0cc1494842a34666d173ec0200
//! The face cells are shaped in and the width of a cell: the font's own values
//! with the owner's choices applied. Split from `terminal_painter.rs`.
use super::{TerminalPainter, glyphs};
use crate::{terminal::BOLD, theme::Theme};
use gpui::*;

/// The owner's choices a `Font` has no field for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FaceOptions {
    /// The weight of bold cells; `None` is a step above the font's.
    pub(crate) bold: Option<FontWeight>,
    /// The cell's width as a factor of the font's own.
    pub(crate) cell_width: f32,
}

impl Default for FaceOptions {
    fn default() -> Self {
        Self {
            bold: None,
            cell_width: 1.,
        }
    }
}

impl TerminalPainter {
    pub(crate) fn set_face_options(&mut self, options: FaceOptions) {
        if self.options.bold != options.bold {
            self.glyphs.clear();
        }
        self.options = options;
    }

    /// The face a cached glyph `style` shapes in.
    pub(super) fn cell_font(&self, font: &Font, style: usize) -> Font {
        let mut styled = glyphs::styled_font(font, style);
        if glyphs::style_modifier(style) & BOLD != 0
            && let Some(weight) = self.options.bold
        {
            styled.weight = weight;
        }
        styled
    }

    /// `cell_font` for the cell modifiers of the protocol.
    #[cfg(test)]
    pub(crate) fn font_for_modifier(&self, font: &Font, modifier: u16) -> Font {
        self.cell_font(font, glyphs::style(modifier))
    }

    /// Called once for each window frame, before its panes are painted.
    pub fn set_appearance(&mut self, font_size: f32, cell_height: f32, theme: Theme) {
        self.images.begin_frame();
        if self.font_size != font_size || self.cell_height != cell_height || self.theme != theme {
            self.font_size = font_size;
            self.cell_height = cell_height;
            self.theme = theme;
            self.glyphs.clear();
            self.cell_width = None;
            self.line_metrics = None;
        }
    }

    /// Glyphs for one cell symbol. Color is left to `paint_glyphs`, so one
    /// shape serves every color the symbol is drawn in.
    pub(super) fn shape(
        &self,
        font: &Font,
        style: usize,
        symbol: &str,
        window: &Window,
    ) -> ShapedLine {
        window.text_system().shape_line(
            SharedString::from(symbol.to_owned()),
            px(self.font_size),
            &[TextRun {
                len: symbol.len(),
                font: self.cell_font(font, style),
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        )
    }

    pub(super) fn configure(&mut self, font: &Font) {
        if self.config.as_ref() != Some(font) {
            self.glyphs.clear();
            self.cell_width = None;
            self.line_metrics = None;
            self.config = Some(font.clone());
        }
    }

    /// `cell_width`, once one was measured; a text field's painter never does.
    pub(super) fn drawn_cell_width(&self) -> Option<f32> {
        self.cell_width.map(|width| width * self.options.cell_width)
    }

    /// The width of a drawn cell. Painting, hit testing, the caret's rectangle
    /// and the size sent to the host all take it from here.
    pub fn cell_width(&mut self, font: &Font, window: &Window, cx: &mut App) -> f32 {
        self.configure(font);
        if let Some(width) = self.drawn_cell_width() {
            return width;
        }
        let width = window
            .text_system()
            .shape_line(
                "M".into(),
                px(self.font_size),
                &[TextRun {
                    len: 1,
                    font: font.clone(),
                    color: rgb(self.theme.foreground).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width
            .to_f64() as f32;
        let _ = cx;
        self.cell_width = Some(width);
        width * self.options.cell_width
    }
}
