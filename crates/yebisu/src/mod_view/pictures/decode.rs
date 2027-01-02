//! A picture's bytes to pixels, on a background thread. The bytes come from a
//! mod: their kind and size must be what the manifest said before any pixel
//! is decoded, and an SVG can name no file.
use super::{
    Error, Result,
    cost::largest_side,
    frames::Frames,
    measure::is_small,
    resample::{Fit, resample},
};
use gpui::{DevicePixels, ParsedSvg, RenderImage, SvgRenderer, SvgSize, size};
use image::{Frame, ImageFormat, ImageReader, Limits, RgbaImage};
use std::{
    io::Cursor,
    sync::{Arc, LazyLock},
};
use yebisu_mod_wire::{AssetKind, AssetManifest, limits};

/// The longest side an SVG is drawn at, in device pixels; larger it is
/// stretched.
pub(super) const VECTOR_SIDE: u32 = 2_048;

/// The stack an SVG is read and drawn on. usvg takes several KiB for each
/// level, and a GCD worker has 512 KiB.
const VECTOR_STACK: usize = 32 << 20;

/// A picture that can be drawn at any size.
#[derive(Clone)]
pub(super) enum Source {
    Pixels(Arc<RenderImage>),
    Playing(Frames),
    /// With the longest side it can be drawn at.
    Vector(Arc<ParsedSvg>, u32),
}

/// How an SVG is read to know what drawing it takes. GPUI keeps what it read
/// to itself; it looks for fonts in the same place.
static MEASURED: LazyLock<usvg::Options<'static>> = LazyLock::new(|| {
    let mut options = usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    let known = usvg::FontResolver::default_font_selector();
    options.font_resolver.select_font = Box::new(move |font, fonts| {
        known(font, fonts).or_else(|| fonts.faces().next().map(|face| face.id))
    });
    options
});

/// How a picture is drawn: the drawn size, sharp pixels, and the colour of
/// one that takes its text's, as 0xRRGGBBAA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Variant {
    pub(crate) fit: Fit,
    pub(crate) pixelated: bool,
    pub(crate) ink: Option<u32>,
}

impl Source {
    /// Reads `bytes`; the frames of an animation if they fit in `room` bytes.
    pub(super) fn read(
        manifest: &AssetManifest,
        bytes: &[u8],
        room: usize,
        vectors: &SvgRenderer,
    ) -> Result<Self> {
        let format = match manifest.kind {
            AssetKind::Png => ImageFormat::Png,
            AssetKind::Jpeg => ImageFormat::Jpeg,
            AssetKind::WebP => ImageFormat::WebP,
            AssetKind::Gif => ImageFormat::Gif,
            AssetKind::Svg => {
                if names_files(bytes) {
                    return Err(Error::Files);
                }
                let (parsed, side) = roomy(|| {
                    let text = std::str::from_utf8(bytes).map_err(|_| Error::Files)?;
                    if !is_small(text) {
                        return Err(Error::Large);
                    }
                    let measured = usvg::Tree::from_str(text, &MEASURED);
                    let measured = measured.map_err(|_| Error::Vector)?;
                    let side = largest_side(&measured).ok_or(Error::Large)?;
                    drop(measured);
                    let parsed = vectors.parse_svg(bytes).map_err(|_| Error::Vector)?;
                    Ok((parsed, side))
                })?;
                return Ok(Self::Vector(Arc::new(parsed), side));
            }
        };
        let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
            .into_dimensions()
            .map_err(Error::Decode)?;
        if (width as usize, height as usize) != (manifest.width, manifest.height) {
            return Err(Error::Size);
        }
        if let Some(frames) = Frames::read(manifest, bytes, room)? {
            return Ok(Self::Playing(frames));
        }
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut held = Limits::default();
        held.max_image_width = Some(limits::IMAGE_DIMENSION as u32);
        held.max_image_height = Some(limits::IMAGE_DIMENSION as u32);
        held.max_alloc = Some(limits::ASSETS_DECODED_BYTES as u64);
        reader.limits(held);
        let mut pixels = reader.decode().map_err(Error::Decode)?.into_rgba8();
        // GPUI uploads BGRA.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Ok(Self::Pixels(Arc::new(texture(pixels))))
    }

    /// The texture of its own pixels, for a picture that has some.
    pub(super) fn texture(&self) -> Option<&Arc<RenderImage>> {
        match self {
            Self::Pixels(image) => Some(image),
            Self::Playing(frames) => Some(&frames.image),
            Self::Vector(..) => None,
        }
    }

    /// The pixels of `variant`. An animation has no other than its own.
    pub(super) fn render(
        &self,
        variant: Variant,
        vectors: &SvgRenderer,
    ) -> Result<Arc<RenderImage>> {
        let fit = variant.fit;
        let image = match self {
            Self::Pixels(image) => {
                let drawn = image.size(0);
                let (width, height) = (u32::from(drawn.width), u32::from(drawn.height));
                let bytes = image.as_bytes(0).unwrap_or_default();
                let pixels = resample(bytes, width, height, fit).ok_or(Error::Size)?;
                Arc::new(textured(fit.w, fit.h, pixels)?)
            }
            Self::Playing(_) => return Err(Error::Size),
            Self::Vector(vector, most) => {
                // A smaller one is stretched where it is drawn.
                let shrink = (*most as f32 / fit.width.max(fit.height) as f32).min(1.);
                let side = |side: u32| DevicePixels(((side as f32 * shrink) as i32).max(1));
                let drawn = SvgSize::ExactSize(size(side(fit.width), side(fit.height)));
                roomy(|| {
                    let image = vectors.render_parsed(vector, drawn);
                    image.map_err(|_| Error::Vector)
                })?
            }
        };
        match variant.ink {
            Some(ink) => inked(&image, ink),
            None => Ok(image),
        }
    }
}

/// Runs `work` on a thread with a stack for deep SVGs and waits for it.
fn roomy<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("mod-svg".into())
            .stack_size(VECTOR_STACK)
            .spawn_scoped(scope, work);
        let thread = thread.map_err(|_| Error::Vector)?;
        thread.join().map_err(|_| Error::Vector)?
    })
}

fn textured(width: u32, height: u32, pixels: Vec<u8>) -> Result<RenderImage> {
    let pixels = RgbaImage::from_raw(width, height, pixels).ok_or(Error::Size)?;
    Ok(texture(pixels))
}

fn texture(pixels: RgbaImage) -> RenderImage {
    RenderImage::new(vec![Frame::new(pixels)])
}

/// `image` in one colour, as strong as it was.
fn inked(image: &RenderImage, ink: u32) -> Result<Arc<RenderImage>> {
    let [red, green, blue, strength] = ink.to_be_bytes();
    let bytes = image.as_bytes(0).unwrap_or_default();
    let pixels = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[.., alpha]| {
            let alpha = u16::from(*alpha) * u16::from(strength) / 255;
            [blue, green, red, alpha as u8]
        })
        .collect();
    let drawn = image.size(0);
    let image = textured(u32::from(drawn.width), u32::from(drawn.height), pixels)?;
    Ok(Arc::new(image))
}

/// Whether an SVG could make the parser open a file: it reads the address of
/// an `image` or `feImage` element from the disk. A compressed one or one
/// with entities could hide such an element, so those are refused as well.
fn names_files(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return true;
    };
    text.contains("<!ENTITY")
        || text.split('<').skip(1).any(|tag| {
            let end = tag.find(|c: char| c.is_whitespace() || matches!(c, '/' | '>'));
            let name = tag.get(..end.unwrap_or(tag.len())).unwrap_or_default();
            let local = name.rsplit(':').next().unwrap_or_default();
            matches!(local, "image" | "feImage")
        })
}
