//! A picture's bytes to pixels, on a background thread. The bytes come from a
//! mod: their kind and size must be what the manifest said before any pixel
//! is decoded, and an SVG can name no file.
use super::{
    Error, Result,
    measure::is_small,
    resample::{Fit, resample},
};
use gpui::{DevicePixels, ParsedSvg, RenderImage, SvgRenderer, SvgSize, size};
use image::{Frame, ImageFormat, ImageReader, Limits, RgbaImage};
use std::{io::Cursor, sync::Arc};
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
    Vector(Arc<ParsedSvg>),
}

/// How a picture is drawn: the drawn size, sharp pixels, and the colour of
/// one that takes its text's, as 0xRRGGBBAA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Variant {
    pub(crate) fit: Fit,
    pub(crate) pixelated: bool,
    pub(crate) ink: Option<u32>,
}

impl Source {
    pub(super) fn read(
        manifest: &AssetManifest,
        bytes: &[u8],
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
                let parsed = roomy(|| {
                    let small = std::str::from_utf8(bytes).is_ok_and(is_small);
                    if !small {
                        return Err(Error::Large);
                    }
                    vectors.parse_svg(bytes).map_err(|_| Error::Vector)
                })?;
                return Ok(Self::Vector(Arc::new(parsed)));
            }
        };
        let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
            .into_dimensions()
            .map_err(Error::Decode)?;
        if (width as usize, height as usize) != (manifest.width, manifest.height) {
            return Err(Error::Size);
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

    /// The pixels of `variant`.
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
            Self::Vector(vector) => {
                let side = |side: u32| DevicePixels(i32::try_from(side).unwrap_or(i32::MAX));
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
