//! The picture of an entry. It is a file of the host that comes in parts; what
//! comes is untrusted, so its size is bounded before and after it is unpacked.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::RenderImage;
use image::{Frame, ImageReader, Limits, RgbaImage};
use std::{io::Cursor, sync::Arc};
use yebisu_scene_wire::ClientControl;

/// Of the file.
const MAX_BYTES: usize = 12 * 1024 * 1024;
/// Of the picture, each way.
const MAX_SIDE: u32 = 8_192;
/// What unpacking it may take.
const MAX_ROOM: u64 = 192 * 1024 * 1024;
/// It is not kept larger than it can be shown.
const SHOWN: (u32, u32) = (1_600, 1_200);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Look {
    /// The host has none.
    #[default]
    None,
    Loading,
    /// All of it is here, or being unpacked.
    Whole,
    /// It cannot be shown.
    Broken,
}

/// The file on its way.
#[derive(Debug, Default)]
pub(super) struct Picture {
    /// The host's path, used to ask for it and for nothing else.
    path: String,
    bytes: Vec<u8>,
    asked: Option<u32>,
    look: Look,
}

/// A part as the host sent it.
#[derive(Debug)]
pub(super) struct Part {
    pub(super) offset: u64,
    pub(super) total: u64,
    pub(super) data: String,
    pub(super) error: String,
}

impl Picture {
    pub(super) fn look(&self) -> Look {
        self.look
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    /// The host named this file. The same one again changes nothing.
    pub(super) fn want(&mut self, path: String) {
        if self.path == path && self.look != Look::Broken {
            return;
        }
        *self = Self {
            look: if path.is_empty() {
                Look::None
            } else {
                Look::Loading
            },
            path,
            ..Self::default()
        };
    }

    /// The next question, if one part is wanted and none is on its way.
    pub(super) fn next(&mut self, id: u32) -> Option<ClientControl> {
        if self.look != Look::Loading || self.asked.is_some() {
            return None;
        }
        self.asked = Some(id);
        Some(ClientControl::Fetch {
            id,
            path: self.path.clone(),
            offset: self.bytes.len() as u64,
        })
    }

    pub(super) fn is_asked(&self, id: u32) -> bool {
        self.asked == Some(id)
    }

    /// The connection is gone; the parts that are here still count.
    pub(super) fn lost(&mut self) {
        self.asked = None;
    }

    /// Takes a part. Returns the file once it is whole.
    pub(super) fn put(&mut self, part: &Part) -> Option<Vec<u8>> {
        self.asked = None;
        let Some(bytes) = self.read(part) else {
            self.broken();
            return None;
        };
        self.bytes.extend(bytes);
        if self.bytes.len() as u64 != part.total {
            return None;
        }
        self.look = Look::Whole;
        Some(std::mem::take(&mut self.bytes))
    }

    /// The part's bytes, if it is the one that was asked for and fits.
    fn read(&self, part: &Part) -> Option<Vec<u8>> {
        let here = self.bytes.len();
        if !part.error.is_empty() || part.offset != here as u64 || part.total > MAX_BYTES as u64 {
            return None;
        }
        let bytes = STANDARD.decode(&part.data).ok()?;
        let after = (here + bytes.len()) as u64;
        (!bytes.is_empty() && after <= part.total).then_some(bytes)
    }

    pub(super) fn broken(&mut self) {
        self.look = Look::Broken;
        self.bytes = Vec::new();
    }
}

/// Unpacks a file, not on the UI thread. Of a moving picture the first one.
pub(super) fn unpack(bytes: &[u8]) -> Option<RgbaImage> {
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

pub(super) fn texture(pixels: RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
