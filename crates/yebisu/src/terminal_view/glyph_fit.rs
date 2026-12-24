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

/// A glyph may leave its cells by this part of one cell, as slanted and
/// accented letters do, before it is fitted.
const OVERHANG: f32 = 0.1;

/// How far a shaped symbol's ink reaches from its origin, at the size it was
/// shaped in. Fonts draw well outside a glyph's advance, or give a narrow
/// symbol the advance of two cells, so the advance alone cannot tell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ink {
    left: Pixels,
    right: Pixels,
}

impl Ink {
    /// Ink that fills its advance.
    pub(super) fn advance(line: &ShapedLine) -> Self {
        Self {
            left: Pixels::ZERO,
            right: line.width,
        }
    }

    /// The ink of `line`, which shapes `symbol`. ASCII keeps the terminal
    /// face's own metrics, and so do characters drawn to meet their
    /// neighbours; a glyph whose font cannot say fills its advance.
    pub(super) fn measure(line: &ShapedLine, symbol: &str, window: &Window) -> Self {
        let whole = Self::advance(line);
        if symbol.is_ascii() || symbol.starts_with(meets_neighbours) {
            return whole;
        }
        let mut ink: Option<Self> = None;
        for run in &line.runs {
            for glyph in &run.glyphs {
                let bounds = symbol
                    .get(glyph.index..)
                    .and_then(|rest| rest.chars().next())
                    .and_then(|ch| {
                        window
                            .text_system()
                            .typographic_bounds(run.font_id, line.font_size, ch)
                            .ok()
                    });
                let Some(bounds) = bounds else {
                    return whole;
                };
                if bounds.size.width <= Pixels::ZERO {
                    continue;
                }
                let left = glyph.position.x + bounds.left();
                let right = glyph.position.x + bounds.right();
                ink = Some(ink.map_or(Self { left, right }, |ink| Self {
                    left: ink.left.min(left),
                    right: ink.right.max(right),
                }));
            }
        }
        ink.unwrap_or(whole)
    }

    fn width(self) -> Pixels {
        self.right - self.left
    }
}

/// Lines, blocks and prompt separators touch or overlap the next cell on
/// purpose; making them smaller would open gaps.
fn meets_neighbours(ch: char) -> bool {
    matches!(ch, '\u{2500}'..='\u{259f}' | '\u{e0a0}'..='\u{e0d7}' | '\u{1fb00}'..='\u{1fbff}')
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
    /// `line` as its font draws it when that stays inside `room`; else its
    /// ink in the middle of `room`, smaller only when wider than that.
    /// `metrics` are the terminal face's ascent and descent: a substituted
    /// font's own would lift or drop its glyphs beside the others.
    pub(super) fn new(
        line: &ShapedLine,
        ink: Ink,
        cell: Point<Pixels>,
        room: Pixels,
        line_height: Pixels,
        (ascent, descent): (Pixels, Pixels),
    ) -> Self {
        let overhang = room * OVERHANG;
        // An exact fit may differ by a rounding error; that is no overlap.
        let fits =
            line.width <= room + px(0.01) && ink.left >= -overhang && ink.right <= room + overhang;
        let (scale, shift) = if fits {
            (1., Pixels::ZERO)
        } else {
            let scale = (room / ink.width()).min(1.);
            let left = (room - ink.width() * scale) / 2.;
            (scale, left - ink.left * scale)
        };
        let (ascent, descent) = (ascent * scale, descent * scale);
        Self {
            baseline: cell + point(shift, (line_height - ascent - descent) / 2. + ascent),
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
