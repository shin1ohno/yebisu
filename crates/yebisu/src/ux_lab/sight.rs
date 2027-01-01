//! What a person can see in the last drawn frame: the characters of the
//! glyphs that were really drawn, where they are, and how well they stand out
//! from what is behind them. Nothing is read from the app's model.
use gpui::{
    AtlasKey, AtlasTextureId, AtlasTile, Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun,
    GlyphId, Hsla, LineLayout, MissingGlyphSink, Pixels, PlatformAtlas, PlatformHeadlessRenderer,
    PlatformTextSystem, Point, RenderGlyphParams, Result, Rgba, ScaledPixels, Scene, Size,
    TextRenderingMode, TileId, point,
};
use parking_lot::{Mutex, RwLock};
use std::{borrow::Cow, collections::HashMap, sync::Arc};

/// Shapes with the real text system and remembers which characters each glyph stood for.
pub struct ReadingText {
    inner: Arc<dyn PlatformTextSystem>,
    clusters: RwLock<HashMap<(FontId, GlyphId), Arc<str>>>,
    /// Where each glyph's ink starts relative to its pen. Asking the real system again would
    /// rasterize the glyph again, so this keeps the one answer GPUI asked for.
    inks: RwLock<HashMap<RenderGlyphParams, Bounds<DevicePixels>>>,
}

impl ReadingText {
    pub fn new(inner: Arc<dyn PlatformTextSystem>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            clusters: RwLock::default(),
            inks: RwLock::default(),
        })
    }

    fn learn(&self, text: &str, layout: &LineLayout) {
        let mut starts: Vec<usize> = layout
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index))
            .collect();
        starts.sort_unstable();
        starts.dedup();
        let mut clusters = self.clusters.write();
        let mut last = None;
        for run in &layout.runs {
            for glyph in &run.glyphs {
                let key = (run.font_id, glyph.id);
                // The second glyph of a cluster (a combining mark) adds no text.
                let again = last.replace(glyph.index) == Some(glyph.index);
                if clusters.contains_key(&key) {
                    continue;
                }
                let end = starts
                    .get(starts.partition_point(|start| *start <= glyph.index))
                    .copied()
                    .unwrap_or(text.len());
                let cluster = match (glyph.id.0, again) {
                    (0, _) => "\u{fffd}",
                    (_, true) => "",
                    _ => text.get(glyph.index..end).unwrap_or("\u{fffd}"),
                };
                clusters.insert(key, cluster.into());
            }
        }
    }

    /// The characters a glyph was drawn for.
    pub fn read(&self, font: FontId, glyph: GlyphId) -> Option<Arc<str>> {
        self.clusters.read().get(&(font, glyph)).cloned()
    }
}

impl PlatformTextSystem for ReadingText {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.inner.add_fonts(fonts)
    }
    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        self.inner.set_missing_glyph_sink(sink);
    }
    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }
    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        self.inner.font_id(descriptor)
    }
    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        self.inner.prewarm_fonts(font_ids);
    }
    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.inner.font_metrics(font_id)
    }
    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.inner.typographic_bounds(font_id, glyph_id)
    }
    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.inner.advance(font_id, glyph_id)
    }
    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let ink = self.inner.glyph_raster_bounds(params)?;
        self.inks.write().insert(params.clone(), ink);
        Ok(ink)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.inner.rasterize_glyph(params, raster_bounds)
    }
    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let layout = self.inner.layout_line(text, font_size, runs);
        self.learn(text, &layout);
        layout
    }
    fn recommended_rendering_mode(&self, font_id: FontId, size: Pixels) -> TextRenderingMode {
        self.inner.recommended_rendering_mode(font_id, size)
    }
    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.inner.glyph_dilation_for_color(color)
    }
}

/// The real atlas, remembering which key each tile was made for.
pub struct ReadingAtlas {
    inner: Arc<dyn PlatformAtlas>,
    keys: Mutex<HashMap<(AtlasTextureId, u32), AtlasKey>>,
}

impl ReadingAtlas {
    pub fn key(&self, tile: &AtlasTile) -> Option<AtlasKey> {
        self.keys
            .lock()
            .get(&(tile.texture_id, tile.tile_id.0))
            .cloned()
    }
}

impl PlatformAtlas for ReadingAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        let tile = self.inner.get_or_insert_with(key.clone(), build)?;
        if let Some(AtlasTile {
            texture_id,
            tile_id: TileId(id),
            ..
        }) = tile
        {
            // Always overwrite: a freed tile's id is reused for another key.
            self.keys.lock().insert((texture_id, id), key);
        }
        Ok(tile)
    }
    fn remove(&self, key: &AtlasKey) {
        self.inner.remove(key);
    }
    fn contains(&self, key: &AtlasKey) -> bool {
        self.inner.contains(key)
    }
}

/// The renderer the lab hands to `HeadlessAppContext::with_platform`.
pub struct ReadingRenderer {
    inner: Box<dyn PlatformHeadlessRenderer>,
    pub atlas: Arc<ReadingAtlas>,
}

impl ReadingRenderer {
    pub fn new(inner: Box<dyn PlatformHeadlessRenderer>) -> Self {
        let atlas = Arc::new(ReadingAtlas {
            inner: inner.sprite_atlas(),
            keys: Mutex::default(),
        });
        Self { inner, atlas }
    }
}

impl PlatformHeadlessRenderer for ReadingRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<image::RgbaImage> {
        self.inner.render_scene_to_image(scene, size)
    }
    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        self.inner.render_scene(scene, size)
    }
    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.atlas.clone()
    }
}

/// One drawn glyph, judged at the centre and corners of its ink box.
#[derive(Clone, Debug)]
pub struct SeenGlyph {
    pub text: Arc<str>,
    /// Pen position on the baseline, and the pen's end, in points.
    pub pen: Point<f32>,
    pub end: f32,
    /// Ink box in points after clipping.
    pub ink: Bounds<Pixels>,
    pub font_size: f32,
    pub fg: Rgba,
    pub bg: Rgba,
    /// Share of the ink box that is inside its clip and not covered.
    pub visible: f32,
    pub order: u32,
}

/// Neighbouring glyphs of one baseline, size and colour, on one ground.
#[derive(Clone, Debug)]
pub struct SeenText {
    pub text: String,
    pub bounds: Bounds<Pixels>,
    pub font_size: f32,
    pub fg: Rgba,
    pub bg: Rgba,
    pub contrast: f32,
    /// The least visible glyph's share.
    pub visible: f32,
}

fn over(top: Rgba, under: Rgba) -> Rgba {
    let mix = |t: f32, u: f32| t * top.a + u * (1.0 - top.a);
    Rgba {
        r: mix(top.r, under.r),
        g: mix(top.g, under.g),
        b: mix(top.b, under.b),
        a: 1.0,
    }
}

pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let channel = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let light = |c: Rgba| 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b);
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

struct Fill {
    order: u32,
    clip: Bounds<ScaledPixels>,
    color: Rgba,
}

/// Quads in paint order, bucketed so that a point meets only its neighbours.
struct Fills {
    fills: Vec<Fill>,
    buckets: HashMap<(i32, i32), Vec<u32>>,
}

const BUCKET: f32 = 128.0;

impl Fills {
    fn new(scene: &Scene) -> Self {
        let mut fills = Vec::new();
        let mut buckets: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for quad in &scene.quads {
            // A gradient or pattern has no one colour; the lab's pixel audit covers it.
            let Some(color) = quad.background.as_solid() else {
                continue;
            };
            if color.a <= 0.0 {
                continue;
            }
            let clip = quad.bounds.intersect(&quad.content_mask.bounds);
            if clip.is_empty() {
                continue;
            }
            let index = fills.len() as u32;
            let cell = |v: ScaledPixels| (v.0 / BUCKET).floor() as i32;
            for x in cell(clip.left())..=cell(clip.right()) {
                for y in cell(clip.top())..=cell(clip.bottom()) {
                    buckets.entry((x, y)).or_default().push(index);
                }
            }
            fills.push(Fill {
                order: quad.order,
                clip,
                color: color.into(),
            });
        }
        Self { fills, buckets }
    }

    /// The background behind draw order `order` at `at`, what a glyph of that order and colour
    /// ends up as, and how much of it the later fills let through.
    fn look(&self, at: Point<ScaledPixels>, order: u32, glyph: Rgba) -> (Rgba, Rgba, f32) {
        let mut bg = Rgba {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        let mut fg = None;
        let mut through = 1.0;
        let cell = (
            (at.x.0 / BUCKET).floor() as i32,
            (at.y.0 / BUCKET).floor() as i32,
        );
        for index in self.buckets.get(&cell).into_iter().flatten() {
            let fill = &self.fills[*index as usize];
            if !fill.clip.contains(&at) {
                continue;
            }
            if fill.order > order {
                let ink = fg.unwrap_or_else(|| over(glyph, bg));
                fg = Some(over(fill.color, ink));
                through *= 1.0 - fill.color.a;
            }
            bg = over(fill.color, bg);
        }
        (bg, fg.unwrap_or_else(|| over(glyph, bg)), through)
    }
}

/// A small coloured shape without words, such as a status dot.
#[derive(Clone, Copy, Debug)]
pub struct SeenMark {
    pub at: Bounds<Pixels>,
    pub color: Rgba,
    pub contrast: f32,
}

/// Solid shapes from 4 to 24 points in both directions that nothing covers.
pub fn marks(scene: &Scene, scale: f32) -> Vec<SeenMark> {
    let fills = Fills::new(scene);
    let small = |v: ScaledPixels| (4.0..=24.0).contains(&(v.0 / scale));
    let mut seen = Vec::new();
    for fill in &fills.fills {
        if !small(fill.clip.size.width) || !small(fill.clip.size.height) {
            continue;
        }
        let (bg, fg, through) = fills.look(fill.clip.center(), fill.order, fill.color);
        if through > 0.05 {
            seen.push(SeenMark {
                at: fill.clip.map(|v| gpui::px(v.0 / scale)),
                color: fg,
                contrast: contrast(fg, bg),
            });
        }
    }
    seen
}

/// Every glyph of the scene, in paint order.
pub fn glyphs(
    scene: &Scene,
    scale: f32,
    atlas: &ReadingAtlas,
    text: &ReadingText,
) -> Vec<SeenGlyph> {
    let fills = Fills::new(scene);
    let mono = scene
        .monochrome_sprites
        .iter()
        .map(|s| (s.order, s.tile, s.bounds, s.content_mask, s.color));
    let white = gpui::white();
    let emoji = scene.polychrome_sprites.iter().map(|s| {
        (
            s.order,
            s.tile,
            s.bounds,
            s.content_mask,
            white.opacity(s.opacity),
        )
    });
    let mut seen = Vec::with_capacity(scene.monochrome_sprites.len());
    for (order, tile, bounds, mask, color) in mono.chain(emoji) {
        let Some(AtlasKey::Glyph(params)) = atlas.key(&tile) else {
            continue;
        };
        let Some(raster) = text.inks.read().get(&params).copied() else {
            continue;
        };
        let origin = bounds.origin - raster.origin.map(ScaledPixels::from);
        let ink = bounds.intersect(&mask.bounds);
        let color: Rgba = color.into();
        let mut visible = 0.0;
        let (mut fg, mut bg, mut best) = (color, color, -1.0);
        for (dx, dy) in [(0.5, 0.5), (0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8)] {
            let at = point(
                bounds.origin.x + bounds.size.width * dx,
                bounds.origin.y + bounds.size.height * dy,
            );
            if !mask.bounds.contains(&at) {
                continue;
            }
            let (under, ink, through) = fills.look(at, order, color);
            // A translucent cover dims (the contrast says how much); only an opaque one hides.
            if through > 0.05 {
                visible += 0.2;
            }
            if through > best {
                (fg, bg, best) = (ink, under, through);
            }
        }
        // A line cut by an edge is cut for all its letters: without this, only
        // the tall ones would go, and "Reason" would read "eason".
        let size = f32::from(params.font_size) * scale;
        let (top, height) = (origin.y.0 - 0.66 * size, 0.76 * size);
        let above = (mask.bounds.top().0 - top).max(0.0);
        let below = (top + height - mask.bounds.bottom().0).max(0.0);
        visible = f32::min(visible, 1.0 - (above + below) / height);
        let advance = text
            .inner
            .advance(params.font_id, params.glyph_id)
            .map_or(0.0, |a| a.width);
        let em = f32::from(params.font_size)
            / text.inner.font_metrics(params.font_id).units_per_em as f32;
        let pen = origin.map(|v| v.0 / scale);
        seen.push(SeenGlyph {
            text: text
                .read(params.font_id, params.glyph_id)
                .unwrap_or_else(|| "\u{fffd}".into()),
            end: pen.x + advance * em,
            pen,
            ink: ink.map(|v| gpui::px(v.0 / scale)),
            font_size: params.font_size.into(),
            fg,
            bg,
            visible,
            order,
        });
    }
    seen
}

/// Joins visible glyphs into runs a person reads as one string.
pub fn runs(mut glyphs: Vec<SeenGlyph>, least_visible: f32) -> Vec<SeenText> {
    glyphs.retain(|glyph| glyph.visible >= least_visible && !glyph.text.is_empty());
    glyphs.sort_by(|a, b| {
        a.pen
            .y
            .total_cmp(&b.pen.y)
            .then(a.pen.x.total_cmp(&b.pen.x))
            .then(a.order.cmp(&b.order))
    });
    let mut runs: Vec<(SeenText, f32, f32)> = Vec::new();
    for glyph in glyphs {
        let contrast = contrast(glyph.fg, glyph.bg);
        if let Some((run, baseline, end)) = runs.last_mut() {
            let gap = glyph.pen.x - *end;
            let ground = |a: f32, b: f32| (a - b).abs() < 0.02;
            let same = (glyph.pen.y - *baseline).abs() < 0.6
                && (glyph.font_size - run.font_size).abs() < 0.01
                && glyph.fg == run.fg
                && ground(glyph.bg.r, run.bg.r)
                && ground(glyph.bg.g, run.bg.g)
                && ground(glyph.bg.b, run.bg.b);
            // One space is up to 0.6 of the size, in a terminal; what stands
            // farther off, such as the sign that closes a tab, is a word apart.
            if same && gap > -0.3 * glyph.font_size && gap < 0.8 * glyph.font_size {
                if gap > 0.15 * glyph.font_size {
                    run.text.push(' ');
                }
                run.text.push_str(&glyph.text);
                run.bounds = run.bounds.union(&glyph.ink);
                run.visible = run.visible.min(glyph.visible);
                run.contrast = run.contrast.min(contrast);
                *end = glyph.end;
                continue;
            }
        }
        runs.push((
            SeenText {
                text: glyph.text.to_string(),
                bounds: glyph.ink,
                font_size: glyph.font_size,
                fg: glyph.fg,
                bg: glyph.bg,
                contrast,
                visible: glyph.visible,
            },
            glyph.pen.y,
            glyph.end,
        ));
    }
    runs.into_iter().map(|(run, _, _)| run).collect()
}
