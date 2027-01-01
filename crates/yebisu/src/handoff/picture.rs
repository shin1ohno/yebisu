//! Whether a picture's bytes reach the end that its own format names. Most
//! decoders refuse one that was cut off. The one for JPEG fills what is
//! missing with grey, the one for WebP can read zeros behind the last byte,
//! and the image crate passes neither on. Damage inside a whole JPEG, GIF or
//! WebP cannot be told: these formats carry no checksum.
use image::ImageFormat;

pub(super) fn is_whole(bytes: &[u8], format: ImageFormat) -> bool {
    match format {
        ImageFormat::Jpeg => jpeg_ends(bytes),
        ImageFormat::WebP => webp_ends(bytes),
        _ => true,
    }
}

/// Follows the segments to the end marker of the first picture. A preview in
/// the metadata has an end marker of its own, which lies inside a segment.
fn jpeg_ends(bytes: &[u8]) -> bool {
    const END: u8 = 0xd9;
    let mut rest = bytes;
    loop {
        // In the picture's own data 0xff stands before a zero or a restart.
        let Some(at) = rest.windows(2).position(|pair| {
            pair[0] == 0xff && !matches!(pair[1], 0x00 | 0x01 | 0xff | 0xd0..=0xd8)
        }) else {
            return false;
        };
        if rest[at + 1] == END {
            return true;
        }
        let segment = &rest[at + 2..];
        let Some(length) = segment.first_chunk().copied().map(u16::from_be_bytes) else {
            return false;
        };
        let Some(next) = segment.get(usize::from(length)..) else {
            return false;
        };
        rest = next;
    }
}

/// The file's head says how much follows its first eight bytes.
fn webp_ends(bytes: &[u8]) -> bool {
    let size = bytes.get(4..).and_then(|rest| rest.first_chunk().copied());
    size.is_some_and(|size| u32::from_le_bytes(size) as usize <= bytes.len() - 8)
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
