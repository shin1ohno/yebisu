//! A mod's pictures (issue 1837). The bytes are a host program's, so they
//! are decoded on a worker against the size their manifest gave, and an
//! animation only up to a limit: a longer one shows its first frame. It plays
//! in the motion layer, which draws the picture alone when a frame is due.
use super::{Error, Result};
use crate::motion::Moving;
use gpui::{
    AnyElement, App, Bounds, Corners, Pixels, RenderImage, Size, Window, canvas, point, prelude::*,
    px, size,
};
use image::{
    AnimationDecoder, Frame, ImageDecoder, ImageFormat, codecs::gif::GifDecoder,
    codecs::webp::WebPDecoder,
};
use std::{io::Cursor, sync::Arc, time::Duration};
use yebisu_mod_wire as wire;

/// The most one picture's frames may take decoded.
const MAX_BYTES: usize = 16 * 1024 * 1024;
/// The most the pictures of one scene may take before an animation in it only
/// shows its first frame.
pub(super) const MAX_SCENE_BYTES: usize = 64 * 1024 * 1024;
/// The most frames of one picture: tiny ones cost far more than their pixels.
const MAX_FRAMES: usize = 1_000;
/// A frame that says less than this is shown for `UNSET`, as browsers do.
const MIN_DELAY: f64 = 11.;
const UNSET: f64 = 100.;

#[cfg(test)]
thread_local! {
    /// The frames painted on this thread.
    pub(super) static PAINTED: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug)]
pub(crate) struct Picture {
    pub(super) image: Arc<RenderImage>,
    /// When each frame ends, in milliseconds from the first one's start.
    ends: Arc<[f64]>,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.image, &other.image)
    }
}

fn refused(error: impl std::fmt::Display) -> Error {
    Error::Picture(error.to_string())
}

impl Picture {
    /// Decodes `bytes`, which are what `manifest` names, playing in at most
    /// `room` bytes. Not for the UI thread.
    pub(crate) fn decode(
        bytes: &[u8],
        manifest: &wire::AssetManifest,
        room: usize,
    ) -> Result<Self> {
        let format = match manifest.kind {
            wire::AssetKind::Png => ImageFormat::Png,
            wire::AssetKind::Jpeg => ImageFormat::Jpeg,
            wire::AssetKind::WebP => ImageFormat::WebP,
            wire::AssetKind::Gif => ImageFormat::Gif,
            wire::AssetKind::Svg => return Err(refused("SVG is not drawn")),
        };
        let expected = (
            u32::try_from(manifest.width).map_err(refused)?,
            u32::try_from(manifest.height).map_err(refused)?,
        );
        // The manifest's size is within the wire's limits; the header's must
        // be that size before a pixel is decoded.
        let sized = |found: (u32, u32)| {
            (found == expected)
                .then_some(())
                .ok_or_else(|| refused("another size than its manifest's"))
        };
        let pixels = manifest.width.checked_mul(manifest.height);
        let frame_bytes = pixels.and_then(|pixels| pixels.checked_mul(4));
        let frame_bytes = frame_bytes
            .filter(|bytes| *bytes <= MAX_BYTES)
            .ok_or_else(|| refused("too large"))?;
        let most = (room.min(MAX_BYTES) / frame_bytes.max(1)).clamp(1, MAX_FRAMES);
        // The canvas, and one frame as stored and as shown: a frame far larger
        // than its picture costs time that no pixel shown accounts for.
        let mut limits = image::Limits::no_limits();
        limits.max_alloc = u64::try_from(frame_bytes * 3).ok();
        let mut frames = match format {
            ImageFormat::Gif => {
                let mut decoder = GifDecoder::new(Cursor::new(bytes)).map_err(refused)?;
                sized(decoder.dimensions())?;
                decoder.set_limits(limits).map_err(refused)?;
                some(decoder.into_frames(), most)?
            }
            ImageFormat::WebP => {
                let decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(refused)?;
                sized(decoder.dimensions())?;
                if decoder.has_animation() {
                    lossy_frames_fit(bytes, expected)?;
                    some(decoder.into_frames(), most)?
                } else {
                    Vec::new()
                }
            }
            _ => {
                let reader = image::ImageReader::with_format(Cursor::new(bytes), format);
                sized(reader.into_dimensions().map_err(refused)?)?;
                Vec::new()
            }
        };
        if frames.is_empty() {
            let still = image::load_from_memory_with_format(bytes, format).map_err(refused)?;
            frames.push(Frame::new(still.into_rgba8()));
        }
        let mut end = 0.;
        let ends = frames.iter().map(|frame| {
            let (numerator, denominator) = frame.delay().numer_denom_ms();
            let delay = f64::from(numerator) / f64::from(denominator.max(1));
            end += if delay < MIN_DELAY { UNSET } else { delay };
            end
        });
        let ends = ends.collect();
        for frame in &mut frames {
            // GPUI draws BGRA.
            for pixel in frame.buffer_mut().pixels_mut() {
                pixel.0.swap(0, 2);
            }
        }
        Ok(Self {
            image: Arc::new(RenderImage::new(frames)),
            ends,
        })
    }

    /// What its frames take decoded.
    pub(super) fn bytes(&self) -> usize {
        let frames = 0..self.image.frame_count();
        let sizes = frames.filter_map(|frame| self.image.as_bytes(frame));
        sizes.map(<[u8]>::len).sum()
    }

    pub(super) fn plays(&self) -> bool {
        self.ends.len() > 1
    }

    /// The frame shown at `ms`, and how long it still is.
    fn at(&self, ms: f64) -> (usize, f64) {
        let Some(whole) = self.ends.last() else {
            return (0, f64::MAX);
        };
        let ms = ms.rem_euclid(*whole);
        let index = self.ends.partition_point(|end| *end <= ms);
        let index = index.min(self.ends.len() - 1);
        (index, self.ends[index] - ms)
    }

    /// The frame at `ms`, as large as its place allows, in its own shape.
    pub(super) fn element(&self, ms: f64) -> AnyElement {
        let image = self.image.clone();
        let (index, _) = self.at(ms);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let place = contained(
                    bounds,
                    image.size(index).map(|side| f32::from(side.0 as u16)),
                );
                let painted =
                    window.paint_image(place, place, Corners::default(), image, index, false);
                if let Err(error) = painted {
                    tracing::warn!(%error, "A mod's picture was not painted");
                }
                #[cfg(test)]
                PAINTED.with(|painted| painted.borrow_mut().push(index));
            },
        )
        .size_full()
        .into_any_element()
    }
}

/// Refuses an animated WebP whose lossy frames say they are larger than the
/// picture. The decoder finds that only after it decoded such a frame, which
/// may be 16,383 pixels wide and high.
fn lossy_frames_fit(bytes: &[u8], (width, height): (u32, u32)) -> Result<()> {
    // After "RIFF", the length and "WEBP".
    for (name, frame) in chunks(bytes.get(12..).unwrap_or_default()) {
        if name != b"ANMF" {
            continue;
        }
        // After the frame's place, duration and flags.
        for (name, data) in chunks(frame.get(16..).unwrap_or_default()) {
            // Three bytes of frame tag and three of start code come first.
            let [_, _, _, _, _, _, w0, w1, h0, h1, ..] = data else {
                continue;
            };
            let side = |low: &u8, high: &u8| u32::from(u16::from_le_bytes([*low, *high]) & 0x3fff);
            if name == b"VP8 " && (side(w0, w1) > width || side(h0, h1) > height) {
                return Err(refused("a frame larger than its picture"));
            }
        }
    }
    Ok(())
}

/// The names and data of the RIFF chunks in `bytes`, as far as they are whole.
fn chunks(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let (header, rest) = bytes.split_at_checked(8)?;
        let (name, length) = header.split_at(4);
        let length = u32::from_le_bytes(length.try_into().ok()?);
        let length = usize::try_from(length).ok()?;
        let data = rest.get(..length)?;
        // An odd length is padded; the last chunk's padding may be missing.
        bytes = rest.get(length + length % 2..).unwrap_or_default();
        Some((name, data))
    })
}

/// The frames of an animation, or only the first of one with more than `most`.
fn some(frames: image::Frames<'_>, most: usize) -> Result<Vec<Frame>> {
    let mut kept = Vec::new();
    for frame in frames {
        if kept.len() == most {
            kept.truncate(1);
            break;
        }
        kept.push(frame.map_err(refused)?);
    }
    Ok(kept)
}

fn contained(bounds: Bounds<Pixels>, image: Size<f32>) -> Bounds<Pixels> {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let scale = (width / image.width.max(1.)).min(height / image.height.max(1.));
    let drawn = size(px(image.width * scale), px(image.height * scale));
    let half = point(drawn.width / 2., drawn.height / 2.);
    Bounds::new(bounds.center() - half, drawn)
}

/// A picture with more than one frame, in the motion layer.
pub(super) struct Playing(pub(super) Picture);

impl Moving for Playing {
    fn draw(&self, _: Size<Pixels>, ms: f64, _: &mut Window, _: &mut App) -> AnyElement {
        self.0.element(ms)
    }

    fn next(&self, ms: f64) -> Duration {
        let (_, left) = self.0.at(ms);
        // Never zero, which would be the display's next frame.
        Duration::from_secs_f64(left.clamp(1., 60_000.) / 1000.)
    }
}
