//! Pictures from the host for a sheet. What comes is untrusted, so the room that
//! unpacking takes is bounded.
use crate::picture_file::{KINDS, PictureFile, ROWS};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::sync::{Arc, Mutex, PoisonError};

/// Of the picture, each way.
pub(crate) const MAX_SIDE: u32 = 8_192;
/// What unpacking may take, with all that the decoder keeps meanwhile: the largest
/// picture of three colours, and its rows. The file and the small picture that is made
/// come on top.
const MAX_ROOM: u64 = 192 * 1024 * 1024 + ROWS;
/// One at a time, so that this is the room for all of them.
static UNPACKING: Mutex<()> = Mutex::new(());
/// It is not kept larger than it can be shown.
const SHOWN: (u32, u32) = (1_600, 1_200);

/// Unpacks a file, not on the UI thread. Of a moving picture the first one.
pub(crate) fn unpack(bytes: &[u8]) -> Option<RgbaImage> {
    // The head of a file can take as much as the picture. A decoder that gave up on
    // another one has left nothing behind.
    let _one = UNPACKING.lock().unwrap_or_else(PoisonError::into_inner);
    let file = PictureFile::open(bytes, KINDS, MAX_SIDE, MAX_ROOM).ok()?;
    let picture = file.picture().ok()?;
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
