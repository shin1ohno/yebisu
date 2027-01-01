//! A picture of the host, decoded for the screen. Its size is checked before
//! its pixels are, so a small file cannot ask for a huge picture.
use crate::terminal_painter::fit_bgra;
use gpui::RenderImage;
use image::{
    DynamicImage, Frame, ImageDecoder as _, ImageFormat, ImageReader, Limits, metadata::Orientation,
};
use std::{io::Cursor, sync::Arc};

/// The most pixels decoded: a 24 megapixel photo.
const MAX_PIXELS: u64 = 24_000_000;
/// What a decoder may allocate: eight bytes for each of those.
const MAX_ALLOC: u64 = MAX_PIXELS * 8;

#[derive(Clone, Debug)]
pub(crate) struct Picture {
    pub(crate) image: Arc<RenderImage>,
    /// The file's own size, as it is held upright.
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// Why a picture is not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    TooLarge { width: u32, height: u32 },
    Damaged,
}

impl Picture {
    /// The picture in `bytes`, or `None` when they start as no format this
    /// app draws.
    pub(super) fn read(bytes: &[u8]) -> Option<Result<Self, Refused>> {
        let format = image::guess_format(bytes).ok()?;
        matches!(
            format,
            ImageFormat::Gif | ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP
        )
        .then(|| Self::decode(bytes, format))
    }

    fn decode(bytes: &[u8], format: ImageFormat) -> Result<Self, Refused> {
        let mut limits = Limits::default();
        limits.max_alloc = Some(MAX_ALLOC);
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(|_| Refused::Damaged)?;
        let (width, height) = decoder.dimensions();
        if width == 0 || height == 0 {
            return Err(Refused::Damaged);
        }
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(Refused::TooLarge { width, height });
        }
        let upright = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut image = DynamicImage::from_decoder(decoder).map_err(|_| Refused::Damaged)?;
        image.apply_orientation(upright);
        let (width, height) = (image.width(), image.height());
        let pixels = fit_bgra(image.into_rgba8());
        Ok(Self {
            image: Arc::new(RenderImage::new(vec![Frame::new(pixels)])),
            width,
            height,
        })
    }

    /// Its size in an area `width` by `height`: whole, in proportion, and
    /// never larger than the file's own.
    pub(crate) fn fitted(&self, (width, height): (f32, f32)) -> (f32, f32) {
        let (own_width, own_height) = (self.width as f32, self.height as f32);
        let scale = (width / own_width).min(height / own_height).clamp(0., 1.);
        (own_width * scale, own_height * scale)
    }
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
