//! Pictures from the host for a sheet. What comes is untrusted, so the room that
//! unpacking takes is bounded.
use gpui::RenderImage;
use image::{Frame, ImageFormat, ImageReader, Limits, RgbaImage};
use std::{
    io::Cursor,
    sync::{Arc, Mutex, PoisonError},
};

/// Of the picture, each way.
pub(crate) const MAX_SIDE: u32 = 8_192;
/// What unpacking may take, with all that the decoder keeps meanwhile. The file and
/// the small picture that is made come on top.
const MAX_ROOM: u64 = 192 * 1024 * 1024;
/// One at a time, so that this is the room for all of them.
static UNPACKING: Mutex<()> = Mutex::new(());
/// It is not kept larger than it can be shown.
const SHOWN: (u32, u32) = (1_600, 1_200);

/// What the decoder keeps at most beside what the limit of the `image` crate
/// counts: that is the finished picture, and nothing else of a JPEG and a WebP.
/// The numbers are from the decoders' sources, and measured.
fn room(format: ImageFormat, (width, height): (u32, u32), bytes: &[u8]) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    match format {
        // Two bytes for each of four colours until the last pass, and the picture.
        // An FF in the data of a picture has a zero behind it, so this finds every
        // one that comes in passes.
        ImageFormat::Jpeg if bytes.windows(2).any(|two| two == [0xff, 0xc2]) => 12 * pixels,
        // The picture, the canvas and the frame of a moving one.
        ImageFormat::WebP => 12 * pixels + 512 * coded(bytes),
        _ => 0,
    }
}

/// Bytes of a WebP that are packed without loss. They can describe 65,536 sets of
/// tables, whatever the size of the picture; 27 bytes make one of 12 KiB.
fn coded(bytes: &[u8]) -> u64 {
    let parts = bytes.windows(8).filter_map(|head| match head {
        [b'V', b'P', b'8', b'L', size @ ..] | [b'A', b'L', b'P', b'H', size @ ..] => {
            let size = <[u8; 4]>::try_from(size).ok()?;
            Some(u64::from(u32::from_le_bytes(size)).min(bytes.len() as u64))
        }
        _ => None,
    });
    parts.sum()
}

/// Unpacks a file, not on the UI thread. Of a moving picture the first one.
pub(crate) fn unpack(bytes: &[u8]) -> Option<RgbaImage> {
    let open = || {
        let reader = ImageReader::new(Cursor::new(bytes));
        reader.with_guessed_format().ok()
    };
    let (mut reader, head) = (open()?, open()?);
    let format = reader.format()?;
    if room(format, head.into_dimensions().ok()?, bytes) > MAX_ROOM {
        return None;
    }
    // A decoder that gave up on another picture has left nothing behind.
    let _one = UNPACKING.lock().unwrap_or_else(PoisonError::into_inner);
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

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
