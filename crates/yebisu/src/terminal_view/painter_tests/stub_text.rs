//! A text system with the widths and fallback fonts of a real one: Latin and
//! Nerd Font icons from a monospaced face, kana and kanji one em wide and
//! emoji wider still from substituted fonts with ascents of their own.
use super::*;
use std::borrow::Cow;

const LATIN: FontId = FontId(1);
const CJK: FontId = FontId(2);
const EMOJI: FontId = FontId(3);

/// The advance of `ch` in em, and the font it comes from.
fn face(ch: char) -> (f32, FontId) {
    match ch {
        '\u{3000}'..='\u{9fff}' => (1., CJK),
        '\u{1f300}'..='\u{1faff}' => (1.25, EMOJI),
        // Substituted for a symbol the terminal face lacks: one em wide, or
        // narrow with its ink well past the advance.
        '①' | '②' => (1., CJK),
        '⏺' => (8. / 14., CJK),
        // A terminal face that gives one-cell symbols two cells.
        '●' | '↑' => (1.2, LATIN),
        _ => (0.6, LATIN),
    }
}

/// Where the ink of `ch` starts and ends, in em.
fn ink(ch: char) -> (f32, f32) {
    match ch {
        '①' | '②' => (0.5 / 14., 13.5 / 14.),
        '⏺' => (0., 13. / 14.),
        '●' => (1. / 14., 13. / 14.),
        '↑' => (5. / 14., 11. / 14.),
        // Slanted: a little outside its cell on both sides.
        'é' => (-0.02, 0.63),
        // Drawn over its edges, to join the next cell.
        '╭' => (-0.1, 0.8),
        _ => (0., face(ch).0),
    }
}

struct StubText;

impl PlatformTextSystem for StubText {
    fn add_fonts(&self, _: Vec<Cow<'static, [u8]>>) -> Result<()> {
        Ok(())
    }
    fn all_font_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn font_id(&self, _: &Font) -> Result<FontId> {
        Ok(LATIN)
    }
    fn font_metrics(&self, font: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font)
    }
    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> Result<Bounds<f32>> {
        let em = NoopTextSystem.font_metrics(font).units_per_em as f32;
        let (left, right) = ink(char::from_u32(glyph.0).unwrap_or_default());
        Ok(Bounds::new(
            point(left * em, 0.),
            size((right - left) * em, em),
        ))
    }
    fn advance(&self, font: FontId, glyph: GlyphId) -> Result<Size<f32>> {
        NoopTextSystem.advance(font, glyph)
    }
    fn glyph_for_char(&self, _: FontId, ch: char) -> Option<GlyphId> {
        Some(GlyphId(u32::from(ch)))
    }
    fn glyph_raster_bounds(&self, _: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        Ok(Bounds::default())
    }
    fn rasterize_glyph(
        &self,
        _: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        Ok((bounds.size, Vec::new()))
    }
    fn layout_line(&self, text: &str, font_size: Pixels, _: &[FontRun]) -> LineLayout {
        let (mut width, mut ascent, mut descent) = (px(0.), px(0.), px(0.));
        let mut runs: Vec<ShapedRun> = Vec::new();
        for (index, ch) in text.char_indices() {
            let (advance, font_id) = face(ch);
            if runs.last().is_none_or(|run| run.font_id != font_id) {
                runs.push(ShapedRun {
                    font_id,
                    glyphs: Vec::new(),
                });
            }
            if let Some(run) = runs.last_mut() {
                run.glyphs.push(ShapedGlyph {
                    id: GlyphId(u32::from(ch)),
                    position: point(width, px(0.)),
                    index,
                    is_emoji: font_id == EMOJI,
                });
            }
            width += font_size * advance;
            let (up, down) = match font_id {
                CJK => (0.88, 0.12),
                EMOJI => (1.1, 0.4),
                _ => (0.984, 0.273),
            };
            ascent = ascent.max(font_size * up);
            descent = descent.max(font_size * down);
        }
        LineLayout {
            font_size,
            width,
            ascent,
            descent,
            runs,
            len: text.len(),
        }
    }
    fn recommended_rendering_mode(&self, _: FontId, _: Pixels) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}

/// Paints one row of `symbols` (`None` is a continuation cell) at 14 pt in
/// 8.4 x 20 cells and returns the painter that did.
pub(super) fn paint_row(symbols: &[Option<&str>], font: Font) -> TerminalPainter {
    let cells = symbols
        .iter()
        .map(|symbol| CellData {
            skip: symbol.is_none(),
            ..cell(symbol.unwrap_or_default())
        })
        .collect::<Vec<_>>();
    let frame = FrameData {
        width: symbols.len() as u16,
        height: 1,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    };
    let dispatcher = TestDispatcher::new(0);
    let mut context =
        TestAppContext::build_with_text_system(dispatcher.clone(), None, Arc::new(StubText));
    let painter = std::rc::Rc::new(std::cell::RefCell::new(TerminalPainter::default()));
    let painted = painter.clone();
    let (_, cx) = context.add_window_view(|_, _| Empty);
    cx.draw(Point::default(), size(px(800.), px(600.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let mut painter = painted.borrow_mut();
                painter.set_appearance(14., 20., Theme::default());
                let cell_width = painter.cell_width(&font, window, cx);
                painter.painted_glyphs.clear();
                painter.paint_frame(
                    &frame,
                    Point::default(),
                    None,
                    Ground::Opaque,
                    cell_width,
                    &font,
                    &[],
                    &[],
                    None,
                    None,
                    window,
                    cx,
                );
            },
        )
        .size_full()
    });
    // Not through `cx`, the window's context: the quit frees that one.
    context.quit();
    dispatcher.run_until_parked();
    painter.take()
}

impl TerminalPainter {
    /// The face the last frame was painted with.
    pub(crate) fn face(&self) -> Option<&Font> {
        self.config.as_ref()
    }
}
