use super::*;
use gpui::{
    Bounds, DevicePixels, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem, Pixels,
    PlatformTextSystem, RenderGlyphParams, Size, TestAppContext, TestDispatcher, TextRenderingMode,
    size,
};
use std::{borrow::Cow, sync::Arc};

use super::super::family::tests::support::{open, press};

/// Two faces a family, Regular and Bold as the bundled font has; every
/// family but "Wide Sans" is fixed-pitch.
struct TwoFaces(NoopTextSystem);

pub(in crate::settings_sheet::view) fn text_system() -> Arc<dyn PlatformTextSystem> {
    Arc::new(TwoFaces(NoopTextSystem::new()))
}

const PROPORTIONAL: usize = 10;

impl PlatformTextSystem for TwoFaces {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        self.0.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
        let sans = usize::from(font.family == "Wide Sans") * PROPORTIONAL;
        Ok(FontId(sans + usize::from(font.weight.0 >= 550.)))
    }
    fn font_metrics(&self, id: FontId) -> FontMetrics {
        self.0.font_metrics(id)
    }
    fn typographic_bounds(&self, id: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.0.typographic_bounds(id, glyph)
    }
    fn advance(&self, id: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        let width = if id.0 >= PROPORTIONAL {
            // A sans can have digits as wide as its M.
            let zero = glyph.0 == u32::from('0');
            if zero { 77. } else { glyph.0 as f32 }
        } else {
            600.
        };
        Ok(size(width, 0.))
    }
    fn glyph_for_char(&self, _: FontId, ch: char) -> Option<GlyphId> {
        Some(GlyphId(u32::from(ch)))
    }
    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        self.0.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.rasterize_glyph(params, bounds)
    }
    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.0.layout_line(text, size, runs)
    }
    fn recommended_rendering_mode(&self, id: FontId, size: Pixels) -> TextRenderingMode {
        self.0.recommended_rendering_mode(id, size)
    }
}

#[test]
fn issue_134_only_weights_the_family_has_are_offered() {
    let named = |real: &'static [u16]| {
        // A family resolves to its nearest face, as font-kit's CSS rule does.
        let resolve = move |font: &Font| {
            let wanted = font.weight.0;
            let nearest = real.iter().enumerate().min_by_key(|(_, weight)| {
                let weight = f32::from(**weight);
                let other_side = (weight > 500.) != (wanted > 500.);
                (other_side, (weight - wanted).abs() as u32)
            });
            FontId(nearest.map_or(0, |(index, _)| index))
        };
        faces(&gpui::font("Test"), resolve)
            .into_iter()
            .map(|(weight, _)| weight)
            .collect::<Vec<_>>()
    };
    assert_eq!(named(&[400, 700]), [400, 700]);
    assert_eq!(named(&[400]), [400]);
    assert_eq!(named(&[300, 400, 700]), [300, 400, 700]);
    assert_eq!(
        named(&[100, 200, 300, 400, 500, 600, 700, 800, 900]),
        [100, 200, 300, 400, 500, 600, 700, 800, 900]
    );
}

#[test]
fn issue_134_the_weight_rows_change_text_and_bold() {
    let mut app =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text_system());
    let (sheet, cx) = open(&mut app, "weights", size(px(1200.), px(1000.)), |_| ());
    assert!(cx.debug_bounds("settings-text-weight-300").is_none());
    let weights = |cx: &mut gpui::VisualTestContext| {
        sheet.view.read_with(cx, |this, _| {
            (this.terminal.font.weight, this.terminal.font.bold_weight)
        })
    };
    assert_eq!(weights(cx), (400, None));
    // Bold is what bold text is already: nothing to store.
    press(cx, "settings-bold-weight-700");
    assert_eq!(weights(cx), (400, None));
    press(cx, "settings-bold-weight-400");
    assert_eq!(weights(cx), (400, Some(400)));
    press(cx, "settings-text-weight-700");
    assert_eq!(weights(cx), (700, Some(400)));
    let file = sheet.file(cx);
    assert_eq!(file["terminal_font_weight"], 700);
    assert_eq!(file["terminal_bold_weight"], 400);
    press(cx, "settings-text-weight-400");
    press(cx, "settings-bold-weight-700");
    let file = sheet.file(cx);
    assert!(file.get("terminal_font_weight").is_none());
    assert!(file.get("terminal_bold_weight").is_none());
    // Not through `cx`, the window's context: the quit frees that one.
    app.quit();
}

#[gpui::test]
fn issue_171_the_letter_spacing_row_steps_and_stops_at_its_ends(cx: &mut TestAppContext) {
    let (sheet, cx) = open(cx, "spacing", size(px(1200.), px(1000.)), |_| ());
    press(cx, "settings-spacing-narrower");
    press(cx, "settings-spacing-narrower");
    assert_eq!(sheet.file(cx)["terminal_cell_width"], 0.9);
    for _ in 0..6 {
        press(cx, "settings-spacing-narrower");
    }
    assert_eq!(sheet.file(cx)["terminal_cell_width"], 0.8);
    for _ in 0..14 {
        press(cx, "settings-spacing-wider");
    }
    assert_eq!(sheet.file(cx)["terminal_cell_width"], 1.3);
    press(cx, "settings-spacing-reset");
    assert!(sheet.file(cx).get("terminal_cell_width").is_none());
}

#[gpui::test]
fn issue_579_a_tap_on_a_shape_switches_its_feature(cx: &mut TestAppContext) {
    let (sheet, cx) = open(cx, "shapes", size(px(1200.), px(1000.)), |this| {
        this.terminal.font.features = vec!["-calt".into(), "-zero".into()];
    });
    press(cx, "settings-shape-zero");
    press(cx, "settings-shape-cv02");
    assert_eq!(
        sheet.file(cx)["terminal_font_features"],
        serde_json::json!(["-calt", "zero", "cv02"])
    );
    press(cx, "settings-shape-zero");
    press(cx, "settings-shape-cv02");
    assert_eq!(
        sheet.file(cx)["terminal_font_features"],
        serde_json::json!(["-calt"])
    );
}

/// The feature tags of a font file's GSUB table.
fn tags(file: &[u8]) -> Vec<String> {
    let bytes = |at: usize, len: usize| file.get(at..at + len).unwrap_or_else(|| panic!("end"));
    let short = |at| usize::from(u16::from_be_bytes([bytes(at, 2)[0], bytes(at, 2)[1]]));
    let long = |at: usize| short(at) << 16 | short(at + 2);
    let table = (0..short(4))
        .map(|index| 12 + 16 * index)
        .find(|at| bytes(*at, 4) == b"GSUB")
        .map(|at| long(at + 8))
        .unwrap_or_else(|| panic!("no GSUB"));
    let list = table + short(table + 6);
    (0..short(list))
        .map(|index| String::from_utf8_lossy(bytes(list + 2 + 6 * index, 4)).into_owned())
        .collect()
}

#[test]
fn issue_579_every_shape_on_offer_is_in_the_bundled_font() {
    for face in ["Regular", "Bold"] {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../assets/fonts/SauceCodePro/SauceCodeProNerdFontMono-{face}.ttf"
        ));
        let tags = tags(&std::fs::read(path).unwrap_or_else(|e| panic!("{e}")));
        for (tag, ..) in SHAPES {
            assert!(tags.iter().any(|has| has == tag), "{face} has no {tag}");
        }
    }
    let samples = TerminalFont {
        features: SHAPES.map(|(tag, ..)| tag.to_owned()).to_vec(),
        ..TerminalFont::default()
    };
    assert!(samples.validate().is_ok());
}
