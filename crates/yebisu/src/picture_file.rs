//! The one place that opens the file of a picture, whoever it comes from. Such a
//! file is untrusted, so nothing of it is looked at before its reader has limits.
//! `clippy.toml` refuses the readers of the `image` crate everywhere else.
use image::{
    DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, ImageResult, Limits,
    error::ImageFormatHint,
};
use std::io::Cursor;

mod need;

/// What yebisu shows. The `image` crate reads more kinds, because other crates turn
/// them on. Some of these read a picture within the file without any limit.
pub(crate) const KINDS: &[ImageFormat] = &[
    ImageFormat::Gif,
    ImageFormat::Jpeg,
    ImageFormat::Png,
    ImageFormat::WebP,
];
/// What the reader of a PNG may keep by its own count beside the picture. That is
/// enough for two copies of every part of a file of 12 MiB. Only a colour profile is
/// unpacked, and one that is larger than this is left out.
pub(crate) const BESIDE: u64 = 32 * 1024 * 1024;
/// What a limit leaves for the few rows that a reader works on, in a picture as wide as
/// 10,000 dots, and for what stands in an ordinary file beside its picture.
pub(crate) const ROWS: u64 = 8 * 1024 * 1024;

/// A file whose head is read, and no more.
pub(crate) struct PictureFile<'a> {
    bytes: &'a [u8],
    kind: ImageFormat,
    decoder: Box<dyn ImageDecoder + 'a>,
    limits: Limits,
}

impl<'a> PictureFile<'a> {
    /// `side` is the limit each way. `room` is the limit for the picture and all that
    /// its reader keeps until it is finished, whatever the form of the file. Only the
    /// file comes on top, and what the reader copies of it, at most three times as
    /// much.
    pub(crate) fn open(
        bytes: &'a [u8],
        kinds: &[ImageFormat],
        side: u32,
        room: u64,
    ) -> ImageResult<Self> {
        #[expect(clippy::disallowed_methods, reason = "the limits follow")]
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let kind = reader.format().filter(|kind| kinds.contains(kind));
        let kind = kind.ok_or_else(|| ImageError::Unsupported(ImageFormatHint::Unknown.into()))?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(side);
        limits.max_image_height = Some(side);
        limits.max_alloc = Some(room);
        limits.reserve(need::of_parts(kind, bytes))?;
        if kind == ImageFormat::Png {
            // It counts for itself, from its first part on, and never tells how much.
            limits.reserve(BESIDE)?;
            let mut head = limits.clone();
            head.max_alloc = Some(BESIDE);
            reader.limits(head);
        } else {
            reader.limits(limits.clone());
        }
        Ok(Self {
            bytes,
            kind,
            decoder: Box::new(reader.into_decoder()?),
            limits,
        })
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.decoder.dimensions()
    }

    /// Unpacks it. Of a moving picture the first one.
    pub(crate) fn picture(mut self) -> ImageResult<DynamicImage> {
        let finished = self.decoder.total_bytes();
        let need = need::of_picture(self.kind, self.size(), finished, self.bytes);
        self.limits.reserve(need)?;
        // Of the rest only a GIF takes, for a frame that is not as large as its picture:
        // five bytes for each dot, of which it counts four.
        self.limits.max_alloc = self.limits.max_alloc.map(|rest| rest - rest / 5);
        self.decoder.set_limits(self.limits)?;
        #[expect(clippy::disallowed_methods, reason = "it has its limits")]
        DynamicImage::from_decoder(self.decoder)
    }
}

#[cfg(test)]
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "most of them are for what is measured on Linux")
)]
mod forms;
#[cfg(test)]
#[path = "picture_file_tests.rs"]
pub(crate) mod tests;

#[cfg(all(test, target_os = "linux"))]
mod room_tests;
