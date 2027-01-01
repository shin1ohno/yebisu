//! A picture that plays (issue 1837). Its bytes are a host program's, so an
//! animation is decoded only up to a limit: a longer one shows its first
//! frame. It plays in the motion layer (`crate::motion`), which draws the
//! picture alone when a frame is due.
use super::{Error, Result};
use gpui::RenderImage;
use image::{
    AnimationDecoder, Frame, ImageDecoder, codecs::gif::GifDecoder, codecs::webp::WebPDecoder,
};
use std::{io::Cursor, sync::Arc};
use yebisu_mod_wire::{AssetKind, AssetManifest};

/// The most one picture's frames may take decoded.
pub(super) const MAX_BYTES: usize = 16 * 1024 * 1024;
/// The most the animations of one view may take before another only shows its
/// first frame.
pub(crate) const MAX_SCENE_BYTES: usize = 64 * 1024 * 1024;
/// The most frames of one picture: tiny ones cost far more than their pixels.
const MAX_FRAMES: usize = 1_000;
/// A frame that says less than this is shown for `UNSET`, as browsers do.
const MIN_DELAY: f64 = 11.;
const UNSET: f64 = 100.;

/// The frames of an animation. They are drawn as they are, scaled where they
/// are painted: making each in the size it is drawn at would cost as much
/// again for every size.
#[derive(Clone, Debug)]
pub(crate) struct Frames {
    pub(crate) image: Arc<RenderImage>,
    /// When each frame ends, in milliseconds from the first one's start.
    ends: Arc<[f64]>,
}

impl Frames {
    /// The frames of `bytes`, whose size is `manifest`'s, if they are more
    /// than one and fit in `room` bytes. Not for the UI thread.
    pub(crate) fn read(
        manifest: &AssetManifest,
        bytes: &[u8],
        room: usize,
    ) -> Result<Option<Self>> {
        if manifest.kind == AssetKind::WebP {
            lossy_frames_fit(bytes, (manifest.width, manifest.height))?;
        }
        let frame_bytes = manifest.width.saturating_mul(manifest.height);
        let frame_bytes = frame_bytes.saturating_mul(4).max(1);
        let most = (room.min(MAX_BYTES) / frame_bytes).min(MAX_FRAMES);
        if most < 2 {
            return Ok(None);
        }
        // The canvas, and one frame as stored and as shown: a frame far larger
        // than its picture costs time that no pixel shown accounts for.
        let mut limits = image::Limits::no_limits();
        limits.max_alloc = u64::try_from(frame_bytes.saturating_mul(3)).ok();
        let frames = match manifest.kind {
            AssetKind::Gif => {
                let mut decoder = GifDecoder::new(Cursor::new(bytes)).map_err(Error::Decode)?;
                decoder.set_limits(limits).map_err(Error::Decode)?;
                decoder.into_frames()
            }
            AssetKind::WebP => {
                let decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(Error::Decode)?;
                if !decoder.has_animation() {
                    return Ok(None);
                }
                decoder.into_frames()
            }
            _ => return Ok(None),
        };
        let mut kept = Vec::new();
        for frame in frames {
            if kept.len() == most {
                return Ok(None);
            }
            kept.push(frame.map_err(Error::Decode)?);
        }
        Ok((kept.len() > 1).then(|| Self::of(kept)))
    }

    fn of(mut frames: Vec<Frame>) -> Self {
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
        Self {
            image: Arc::new(RenderImage::new(frames)),
            ends,
        }
    }

    /// What they take decoded.
    pub(super) fn bytes(&self) -> usize {
        let frames = 0..self.image.frame_count();
        let sizes = frames.filter_map(|frame| self.image.as_bytes(frame));
        sizes.map(<[u8]>::len).sum()
    }

    /// The frame shown at `ms`, and how long it still is.
    pub(super) fn at(&self, ms: f64) -> (usize, f64) {
        let Some(whole) = self.ends.last() else {
            return (0, f64::MAX);
        };
        let ms = ms.rem_euclid(*whole);
        let index = self.ends.partition_point(|end| *end <= ms);
        let index = index.min(self.ends.len() - 1);
        (index, self.ends[index] - ms)
    }
}

/// Refuses an animated WebP whose lossy frames say they are larger than the
/// picture. The decoder finds that only after it decoded such a frame, which
/// may be 16,383 pixels wide and high.
fn lossy_frames_fit(bytes: &[u8], (width, height): (usize, usize)) -> Result<()> {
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
            let side =
                |low: &u8, high: &u8| usize::from(u16::from_le_bytes([*low, *high]) & 0x3fff);
            if name == b"VP8 " && (side(w0, w1) > width || side(h0, h1) > height) {
                return Err(Error::Size);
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
