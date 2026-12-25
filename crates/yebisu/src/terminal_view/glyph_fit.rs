//! Keeps each cell's symbol inside the cells it stands for and on one
//! baseline with the rest of its row, whichever font its glyphs come from.
use super::*;

/// The columns the symbol at `index` may cover: two when the host gave it a
/// continuation cell, or when a blank follows for it to spill into, as a text
/// emoji before a space does; else one, so it never covers the next character.
pub(super) fn room(
    frame: &FrameData,
    area: &[Span],
    index: usize,
    in_bar: &impl Fn(usize) -> bool,
) -> f32 {
    let width = usize::from(frame.width);
    let (column, row) = (index % width + 1, index / width);
    let Some(next) = frame.cells.get(index + 1).filter(|_| column < width) else {
        return 1.;
    };
    let blank = || {
        matches!(next.symbol.as_str(), "" | " ")
            && !in_bar(index + 1)
            && covers(area, column as u16, row as u16)
    };
    if next.skip || blank() { 2. } else { 1. }
}

/// Where and how large one shaped cell symbol is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fitted {
    /// The first glyph's origin, on the baseline.
    pub(super) baseline: Point<Pixels>,
    pub(super) font_size: Pixels,
    pub(super) width: Pixels,
    scale: f32,
}

impl Fitted {
    /// `line` at its own size, or as much smaller as it takes to be no wider
    /// than `room`. `metrics` are the terminal face's ascent and descent: a
    /// substituted font's own would lift or drop its glyphs beside the others.
    pub(super) fn new(
        line: &ShapedLine,
        cell: Point<Pixels>,
        room: Pixels,
        line_height: Pixels,
        (ascent, descent): (Pixels, Pixels),
    ) -> Self {
        // An exact fit may differ by a rounding error; that is no overlap.
        let scale = if line.width > room + px(0.01) {
            room / line.width
        } else {
            1.
        };
        let (ascent, descent) = (ascent * scale, descent * scale);
        Self {
            baseline: cell + point(px(0.), (line_height - ascent - descent) / 2. + ascent),
            font_size: line.font_size * scale,
            width: line.width * scale,
            scale,
        }
    }

    /// `ShapedLine::paint` without its per-call layer, whose BoundsTree insert
    /// would otherwise run once per cell.
    pub(super) fn paint(self, line: &ShapedLine, color: Rgba, window: &mut Window) -> Result<()> {
        #[cfg(test)]
        crate::theme_picker::legibility::glyphs_painted(self.baseline, color);
        for run in &line.runs {
            for glyph in &run.glyphs {
                let position = self.baseline + point(glyph.position.x * self.scale, px(0.));
                #[cfg(test)]
                tests::painted::record(position.x, glyph.is_emoji);
                if glyph.is_emoji {
                    window.paint_emoji(position, run.font_id, glyph.id, self.font_size)?;
                } else {
                    let (font, size) = (run.font_id, self.font_size);
                    window.paint_glyph(position, font, glyph.id, size, color.into())?;
                }
            }
        }
        Ok(())
    }
}

impl TerminalPainter {
    /// The terminal face's ascent and descent at the current size.
    pub(super) fn line_metrics(&mut self, font: &Font, window: &Window) -> (Pixels, Pixels) {
        if let Some(metrics) = self.line_metrics {
            return metrics;
        }
        let line = self.shape(font, 0, "M", window);
        *self.line_metrics.insert((line.ascent, line.descent))
    }
}
