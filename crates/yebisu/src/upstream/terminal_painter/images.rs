// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal_painter/images.rs at 398c132a06723a0cc1494842a34666d173ec0200
//! Images a pane places through Herdr's graphics scene.
//!
//! The worker hands over each image's encoded bytes once; this module turns
//! them into textures off the UI thread, keeps a bounded set of them, and maps
//! each placement onto the same cell grid the text uses. Bytes are untrusted:
//! decoding is capped in pixels and memory, and textures are scaled down to a
//! size every GPU atlas accepts.

use crate::{Error, Result};
use gpui::{App, Bounds, Pixels, RenderImage, Window, point, px, size};
use image::{Frame, ImageFormat, ImageReader, Limits, RgbaImage, imageops::FilterType};
use sheprd_client::{
    MAX_IMAGE_SIDE, SurfaceImage, SurfaceImages,
    protocol::{
        SurfaceGraphicsAssetKey, SurfaceGraphicsFormat, SurfaceGraphicsPlacement,
        SurfaceGraphicsSource, SurfaceGraphicsTarget, SurfaceRect,
    },
};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Decoded bytes one PNG may allocate.
const MAX_DECODE_BYTES: u64 = 128 * 1024 * 1024;
/// Textures are scaled to fit this side, which every GPUI atlas accepts.
const MAX_TEXTURE_SIDE: u32 = 4_096;
/// Decoded texture bytes kept per window.
const MAX_TEXTURE_BYTES: usize = 256 * 1024 * 1024;
/// Textures, failures, and decodes in flight kept per window.
const MAX_ENTRIES: usize = 128;
/// Decodes running at once; further images wait for a later paint.
const MAX_DECODES: usize = 2;
/// A texture no paint used for this long is released.
const IDLE: Duration = Duration::from_secs(60);

#[path = "../../terminal_view/image_release.rs"]
mod release;
#[path = "../../terminal_view/image_slots.rs"]
mod slots;

/// Whether nothing has shown a thing for `IDLE`. A screen nobody touches is
/// not painted either, so time alone would drop a picture that is still on it.
fn idle(used: Instant, painted: u64, now: Instant, frame: u64) -> bool {
    now.saturating_duration_since(used) >= IDLE && (frame == 0 || painted + 2 < frame)
}

/// Kitty draws `z < 0` below text and anything else above it.
pub(crate) fn below_text(z: i32) -> bool {
    z < 0
}

/// Which frame's placements to paint: the main grid's or one popup's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageTarget<'a> {
    Main,
    Pane(&'a str),
    Popup(&'a str),
}

impl ImageTarget<'_> {
    fn places(self, source: &SurfaceGraphicsSource) -> bool {
        match (self, source) {
            (
                Self::Main,
                SurfaceGraphicsSource::Terminal {
                    target: SurfaceGraphicsTarget::Pane { .. },
                    ..
                }
                | SurfaceGraphicsSource::PaneLayer { .. },
            ) => true,
            (
                Self::Pane(id),
                SurfaceGraphicsSource::Terminal {
                    target: SurfaceGraphicsTarget::Pane { pane_id },
                    ..
                }
                | SurfaceGraphicsSource::PaneLayer { pane_id, .. },
            ) => id == pane_id,
            (
                Self::Popup(id),
                SurfaceGraphicsSource::Terminal {
                    target: SurfaceGraphicsTarget::Popup { terminal_id },
                    ..
                },
            ) => id == terminal_id,
            _ => false,
        }
    }
}

/// The serials of the images this app read itself; the half below numbers the
/// daemon's.
const OWN: u64 = 1 << 63;

/// An image this app read itself (Herdr 2), ready to draw.
#[derive(Clone, Debug)]
pub(crate) struct ReadyImage {
    serial: u64,
    texture: Arc<RenderImage>,
    size: (u32, u32),
    bytes: usize,
}

impl ReadyImage {
    /// `pixels` as `fit_bgra` left them, of an image of `size` pixels.
    pub(crate) fn new(pixels: RgbaImage, size: (u32, u32)) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(OWN);
        Self {
            serial: NEXT.fetch_add(1, Ordering::Relaxed),
            bytes: pixels.as_raw().len(),
            texture: Arc::new(texture(pixels)),
            size,
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(test)]
    pub(crate) fn pixels(&self) -> &[u8] {
        self.texture.as_bytes(0).unwrap_or_default()
    }
}

/// A ready image on the frame, in its cells. It can begin before the frame
/// and reach past it; `clip` is what it may paint.
#[derive(Clone, Debug)]
pub(crate) struct PlacedReady {
    pub(crate) pane_id: Arc<str>,
    pub(crate) image: ReadyImage,
    /// Left, top, width and height.
    pub(crate) at: [f32; 4],
    /// The part of the image shown, in its pixels: x, y, width, height.
    pub(crate) source: [u32; 4],
    pub(crate) clip: SurfaceRect,
    pub(crate) z: i32,
}

impl PlacedReady {
    fn geometry(
        &self,
        origin: gpui::Point<Pixels>,
        cell: (f32, f32),
        grid: Bounds<Pixels>,
    ) -> Option<ImageGeometry> {
        let cells = |x: f32, y: f32, width: f32, height: f32| {
            Bounds::new(
                origin + point(px(x * cell.0), px(y * cell.1)),
                size(px(width * cell.0), px(height * cell.1)),
            )
        };
        let [left, top, width, height] = self.at;
        let [x, y, w, h] = self.source.map(|side| side as f32);
        if width <= 0. || height <= 0. || w <= 0. || h <= 0. {
            return None;
        }
        let clip = self.clip;
        let clip = cells(
            clip.x.into(),
            clip.y.into(),
            clip.width.into(),
            clip.height.into(),
        );
        let visible = cells(left, top, width, height)
            .intersect(&clip)
            .intersect(&grid);
        if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
            return None;
        }
        let (across, down) = (width / w, height / h);
        let image = cells(
            left - x * across,
            top - y * down,
            self.size().0 * across,
            self.size().1 * down,
        );
        Some(ImageGeometry { visible, image })
    }

    fn size(&self) -> (f32, f32) {
        (self.image.size.0 as f32, self.image.size.1 as f32)
    }
}

/// The placements one frame paints, with the pixels they refer to.
#[derive(Clone, Copy)]
pub(crate) struct PlacedImages<'a> {
    pub(crate) placements: &'a [SurfaceGraphicsPlacement],
    pub(crate) images: &'a SurfaceImages,
    pub(crate) ready: &'a [PlacedReady],
    pub(crate) target: ImageTarget<'a>,
}

impl<'a> PlacedImages<'a> {
    fn ready(self) -> impl Iterator<Item = &'a PlacedReady> {
        self.ready.iter().filter(move |placed| match self.target {
            ImageTarget::Main => true,
            ImageTarget::Pane(id) => *id == *placed.pane_id,
            ImageTarget::Popup(_) => false,
        })
    }

    fn placed(self) -> impl Iterator<Item = &'a SurfaceGraphicsPlacement> {
        self.placements
            .iter()
            .filter(move |placement| self.target.places(&placement.asset.source))
    }
}

/// Where a placement lands: the visible part, and the whole image positioned
/// so its source rectangle fills that part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageGeometry {
    pub(crate) visible: Bounds<Pixels>,
    pub(crate) image: Bounds<Pixels>,
}

/// Maps a placement onto the grid at `origin`, as Herdr's own client does:
/// the leading pixel offsets shrink the image inside its cells, and the
/// source rectangle (zero meaning the whole image) is stretched over the
/// rest. Offsets arrive in the whole-pixel cell size this client reported.
///
/// `snap` puts a point on the device's pixels. Both corners take it before a
/// `Bounds` forms its size, as `grid_rect` does for backgrounds: a program may
/// place one image as a strip per row, and strips that share an edge must end
/// and start on the same pixel.
pub(crate) fn geometry(
    placement: &SurfaceGraphicsPlacement,
    origin: gpui::Point<Pixels>,
    cell: (f32, f32),
    grid: Bounds<Pixels>,
    snap: impl Fn(gpui::Point<Pixels>) -> gpui::Point<Pixels>,
) -> Option<ImageGeometry> {
    let key = &placement.asset;
    let (cell_width, cell_height) = cell;
    let span = |start: u16, cells: u32, offset: u32, cell: f32| {
        let reported = cell.round().max(1.);
        let offset = (offset as f32).min(cells as f32 * reported - 1.).max(0.) * cell / reported;
        let start = f32::from(start);
        (start * cell + offset, (start + cells as f32) * cell)
    };
    let source = |start: u32, length: u32, image: u32| {
        let length = if length == 0 { image } else { length };
        let length = length.min(image.checked_sub(start)?);
        (length > 0).then_some((start as f32, length as f32))
    };
    let (left, right) = span(placement.x, placement.cols, placement.x_offset, cell_width);
    let (top, bottom) = span(placement.y, placement.rows, placement.y_offset, cell_height);
    let (source_x, source_width) =
        source(placement.source_x, placement.source_width, key.image_width)?;
    let (source_y, source_height) = source(
        placement.source_y,
        placement.source_height,
        key.image_height,
    )?;
    if right <= left || bottom <= top {
        return None;
    }
    let near = snap(origin + point(px(left), px(top)));
    let far = snap(origin + point(px(right), px(bottom)));
    let target = Bounds::from_corners(near, far);
    let visible = Bounds::from_corners(
        near.max(&snap(grid.origin)),
        far.min(&snap(grid.bottom_right())),
    );
    if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
        return None;
    }
    let (width, height) = (f32::from(target.size.width), f32::from(target.size.height));
    let (scale_x, scale_y) = (width / source_width, height / source_height);
    let image = Bounds::new(
        target.origin - point(px(source_x * scale_x), px(source_y * scale_y)),
        size(
            px(key.image_width as f32 * scale_x),
            px(key.image_height as f32 * scale_y),
        ),
    );
    Some(ImageGeometry { visible, image })
}

/// Decodes `data` into the BGRA texture GPUI uploads, scaled to fit
/// `MAX_TEXTURE_SIDE`. The placement keeps mapping onto the key's size.
pub(crate) fn decode(key: &SurfaceGraphicsAssetKey, data: &[u8]) -> Result<RgbaImage> {
    if !sheprd_client::valid_asset(key, data) {
        return Err(Error::PaneImageLimit);
    }
    let (width, height) = (key.image_width, key.image_height);
    let pixels = match key.format {
        SurfaceGraphicsFormat::Rgb => RgbaImage::from_raw(
            width,
            height,
            data.as_chunks::<3>()
                .0
                .iter()
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 0xff])
                .collect(),
        ),
        SurfaceGraphicsFormat::Rgba => RgbaImage::from_raw(width, height, data.to_vec()),
        SurfaceGraphicsFormat::Png => {
            let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
            let mut limits = Limits::default();
            limits.max_image_width = Some(MAX_IMAGE_SIDE);
            limits.max_image_height = Some(MAX_IMAGE_SIDE);
            limits.max_alloc = Some(MAX_DECODE_BYTES);
            reader.limits(limits);
            Some(
                reader
                    .decode()
                    .map_err(Error::PaneImageDecode)?
                    .into_rgba8(),
            )
        }
    };
    Ok(fit_bgra(pixels.ok_or(Error::PaneImageLimit)?))
}

/// `pixels` scaled to fit `MAX_TEXTURE_SIDE` and in the BGRA order GPUI
/// uploads.
pub(crate) fn fit_bgra(mut pixels: RgbaImage) -> RgbaImage {
    let (width, height) = pixels.dimensions();
    if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
        let scale = f64::from(MAX_TEXTURE_SIDE) / f64::from(width.max(height));
        let fit = |side: u32| ((f64::from(side) * scale).round() as u32).clamp(1, MAX_TEXTURE_SIDE);
        pixels = image::imageops::resize(&pixels, fit(width), fit(height), FilterType::Triangle);
    }
    for pixel in pixels.as_chunks_mut::<4>().0.iter_mut() {
        pixel.swap(0, 2);
    }
    pixels
}

enum State {
    Decoding,
    Ready(Arc<RenderImage>),
    Failed,
}

struct Entry {
    /// The daemon's image it came from; `None` until a paint starts its
    /// decode, and for one this app read itself.
    key: Option<SurfaceGraphicsAssetKey>,
    state: State,
    bytes: usize,
    used: Instant,
    tick: u64,
    /// The window frame that placed it last, or the one before the last that
    /// showed it for want of its replacement.
    frame: u64,
}

/// What a paint should do about one image.
pub(crate) enum Lookup {
    Ready(Arc<RenderImage>),
    /// Start decoding it; the entry now counts as in flight.
    Decode,
    /// Decoding, failed, or no room to start yet.
    Wait,
}

type Finished = Arc<Mutex<Vec<(u64, Result<RgbaImage>)>>>;

/// Textures for one window, keyed by the serial of the bytes they came from,
/// so a key delivered again (another connection or boot) never reuses a stale
/// texture. Evicted textures leave GPUI's atlas at the next paint.
#[derive(Default)]
pub(crate) struct ImageCache {
    entries: HashMap<u64, Entry>,
    bytes: usize,
    decoding: usize,
    tick: u64,
    /// Window frames so far; each paints every pane, one `tick` a pane.
    frame: u64,
    finished: Finished,
    /// What each placement showed last.
    slots: slots::Slots,
    /// Textures `has_room` gave up, released by the next paint; never more
    /// than the set held.
    replaced: Vec<Arc<RenderImage>>,
}

impl ImageCache {
    /// Starts a window frame, before the paints of its panes.
    pub(crate) fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// Starts a paint: applies finished decodes and returns textures to
    /// release from the atlas.
    pub(crate) fn begin(&mut self, now: Instant) -> Vec<Arc<RenderImage>> {
        self.tick += 1;
        let finished =
            std::mem::take(&mut *self.finished.lock().unwrap_or_else(PoisonError::into_inner));
        for (serial, result) in finished {
            self.finish(serial, result.map(|pixels| Arc::new(texture(pixels))));
        }
        self.evict(now)
    }

    #[cfg(test)]
    pub(crate) fn lookup(&mut self, serial: u64, now: Instant) -> Lookup {
        self.lookup_for(serial, now, false)
    }

    /// `lookup` for a placement that `replaces` a picture it still shows.
    pub(crate) fn lookup_for(&mut self, serial: u64, now: Instant, replaces: bool) -> Lookup {
        if let Some(entry) = self.entries.get_mut(&serial) {
            entry.used = now;
            entry.tick = self.tick;
            entry.frame = self.frame;
            return match &entry.state {
                State::Ready(texture) => Lookup::Ready(texture.clone()),
                State::Decoding | State::Failed => Lookup::Wait,
            };
        }
        if self.decoding >= MAX_DECODES || !self.has_room(replaces) {
            return Lookup::Wait;
        }
        self.decoding += 1;
        self.entries.insert(
            serial,
            Entry {
                key: None,
                state: State::Decoding,
                bytes: 0,
                used: now,
                tick: self.tick,
                frame: self.frame,
            },
        );
        Lookup::Decode
    }

    /// Whether one more image fits. A program that draws a new picture several
    /// times a second fills the set long before any is idle, so a full set
    /// gives up the entry unused for longest. Entries of this window frame and
    /// the one before stay: another pane shows them, or this frame may come to
    /// them yet, and giving them up would decode them again without end.
    ///
    /// The bytes of a picture are known once it is decoded, so the set can pass
    /// `MAX_TEXTURE_BYTES` by the decodes in flight and no more. One that
    /// `replaces` a picture on screen need not wait for bytes: the old one
    /// makes room as soon as it is there.
    fn has_room(&mut self, replaces: bool) -> bool {
        while self.entries.len() >= MAX_ENTRIES || (!replaces && self.bytes >= MAX_TEXTURE_BYTES) {
            let Some(entry) = self
                .oldest_off_screen()
                .and_then(|serial| self.entries.remove(&serial))
            else {
                return false;
            };
            self.bytes -= entry.bytes;
            if let State::Ready(texture) = entry.state {
                self.replaced.push(texture);
            }
        }
        true
    }

    /// The entry unused for longest of those neither this window frame nor
    /// the one before placed.
    fn oldest_off_screen(&self) -> Option<u64> {
        self.entries
            .iter()
            .filter(|(_, entry)| {
                !matches!(entry.state, State::Decoding) && entry.frame + 1 < self.frame
            })
            .min_by_key(|(_, entry)| (entry.frame, entry.tick))
            .map(|(serial, _)| *serial)
    }

    /// The texture of an image that needs no decoding, kept like the others
    /// so that it leaves the atlas once no paint uses it for a while, or for
    /// the room of those that are drawn. `core/pictures` bounds how many a
    /// terminal, and all of them, hold.
    fn own(&mut self, image: &ReadyImage, now: Instant) -> Arc<RenderImage> {
        let entry = self.entries.entry(image.serial).or_insert_with(|| {
            self.bytes += image.bytes;
            Entry {
                key: None,
                state: State::Ready(image.texture.clone()),
                bytes: image.bytes,
                used: now,
                tick: self.tick,
                frame: self.frame,
            }
        });
        entry.used = now;
        entry.tick = self.tick;
        entry.frame = self.frame;
        image.texture.clone()
    }

    pub(crate) fn finish(&mut self, serial: u64, result: Result<Arc<RenderImage>>) {
        let Some(entry) = self
            .entries
            .get_mut(&serial)
            .filter(|entry| matches!(entry.state, State::Decoding))
        else {
            return;
        };
        self.decoding -= 1;
        match result {
            Ok(texture) => {
                let dimensions = texture.size(0);
                entry.bytes = (dimensions.width.0.max(0) as usize)
                    .saturating_mul(dimensions.height.0.max(0) as usize)
                    .saturating_mul(4);
                self.bytes += entry.bytes;
                entry.state = State::Ready(texture);
            }
            Err(error) => {
                tracing::debug!(category = "pane_images", %error, "image not shown");
                entry.state = State::Failed;
            }
        }
    }

    /// Drops idle entries, then the least recently used ones while over
    /// budget. Decodes in flight and what this window frame or the one before
    /// placed stay: every pane is a paint of its own, and panes that hold more
    /// than the budget together would decode in turns.
    fn evict(&mut self, now: Instant) -> Vec<Arc<RenderImage>> {
        self.slots.forget_idle(now, self.frame);
        let mut released = std::mem::take(&mut self.replaced);
        let mut remove = |entries: &mut HashMap<u64, Entry>, bytes: &mut usize, serial| {
            if let Some(entry) = entries.remove(&serial) {
                *bytes -= entry.bytes;
                if let State::Ready(texture) = entry.state {
                    released.push(texture);
                }
            }
        };
        let idle: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                !matches!(entry.state, State::Decoding)
                    && idle(entry.used, entry.frame, now, self.frame)
            })
            .map(|(serial, _)| *serial)
            .collect();
        for serial in idle {
            remove(&mut self.entries, &mut self.bytes, serial);
        }
        while self.bytes > MAX_TEXTURE_BYTES || self.entries.len() > MAX_ENTRIES {
            let Some(serial) = self.oldest_off_screen() else {
                break;
            };
            remove(&mut self.entries, &mut self.bytes, serial);
        }
        released
    }

    /// The entries and texture bytes kept, for tests of a long run.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> (usize, usize) {
        (self.entries.len(), self.bytes)
    }

    /// Starts a paint and drops the textures it evicts from the atlas. A
    /// paint with placements does this as it prepares them; one without must
    /// call it, or the textures of images that went away stay resident.
    pub(crate) fn release_idle(&mut self, window: &mut Window) {
        for texture in self.begin(Instant::now()) {
            let _ = window.drop_image(texture);
        }
    }

    fn spawn(
        &self,
        image: &SurfaceImage,
        key: &SurfaceGraphicsAssetKey,
        window: &Window,
        cx: &App,
    ) {
        let (serial, data, key) = (image.serial(), image.data().clone(), key.clone());
        let finished = self.finished.clone();
        let decoded = cx
            .background_executor()
            .spawn(async move { decode(&key, &data) });
        window
            .spawn(cx, async move |cx| {
                let result = decoded.await;
                finished
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((serial, result));
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }
}

#[cfg(test)]
impl super::TerminalPainter {
    /// Where paints since the last call drew images, and their z.
    pub(crate) fn drawn_images(&mut self) -> Vec<(i32, Bounds<Pixels>)> {
        std::mem::take(&mut self.painted_images)
    }
}

pub(crate) fn texture(pixels: RgbaImage) -> RenderImage {
    RenderImage::new(vec![Frame::new(pixels)])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
