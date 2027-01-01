//! Pictures from the host for a sheet. What comes is untrusted, so the room that
//! unpacking takes is bounded.
use gpui::RenderImage;
use image::{Frame, ImageReader, Limits, RgbaImage};
use std::{io::Cursor, sync::Arc};

/// Of the picture, each way.
pub(crate) const MAX_SIDE: u32 = 8_192;
/// What unpacking it may take.
const MAX_ROOM: u64 = 192 * 1024 * 1024;
/// It is not kept larger than it can be shown.
const SHOWN: (u32, u32) = (1_600, 1_200);

/// Unpacks a file, not on the UI thread. Of a moving picture the first one.
pub(crate) fn unpack(bytes: &[u8]) -> Option<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ROOM);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let (width, height) = SHOWN;
    let picture = if picture.width() > width || picture.height() > height {
        picture.thumbnail(width, height)
    } else {
        picture
    };
    let mut pixels = picture.into_rgba8();
    for pixel in pixels.pixels_mut() {
        // GPUI's order of the colours.
        pixel.0.swap(0, 2);
    }
    Some(pixels)
}

pub(crate) fn texture(pixels: RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}
