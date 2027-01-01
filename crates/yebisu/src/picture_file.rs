//! The one place that opens the file of a picture, whoever it comes from. Such a
//! file is untrusted, so nothing of it is looked at before its reader has limits.
//! `clippy.toml` refuses the readers of the `image` crate everywhere else.
use image::{
    DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, ImageResult, Limits,
    error::ImageFormatHint,
};
use std::io::Cursor;

/// What yebisu shows. The `image` crate reads more kinds, because other crates turn
/// them on. Some of these read a picture within the file without any limit.
pub(crate) const KINDS: &[ImageFormat] = &[
    ImageFormat::Gif,
    ImageFormat::Jpeg,
    ImageFormat::Png,
    ImageFormat::WebP,
];
/// What a PNG may keep beside the picture. That is enough for two copies of every
/// part of a file of 12 MiB. Only a colour profile is unpacked, and one that is
/// larger than this is left out.
pub(crate) const BESIDE: u64 = 32 * 1024 * 1024;

/// A file whose head is read, and no more.
pub(crate) struct PictureFile<'a> {
    kind: ImageFormat,
    decoder: Box<dyn ImageDecoder + 'a>,
    limits: Limits,
}

impl<'a> PictureFile<'a> {
    /// `side` is the limit each way, `room` the bytes for the picture and all that
    /// its reader counts beside it.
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
            kind,
            decoder: Box::new(reader.into_decoder()?),
            limits,
        })
    }

    pub(crate) fn kind(&self) -> ImageFormat {
        self.kind
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.decoder.dimensions()
    }

    /// Unpacks it. Of a moving picture the first one.
    pub(crate) fn picture(mut self) -> ImageResult<DynamicImage> {
        self.limits.reserve(self.decoder.total_bytes())?;
        self.decoder.set_limits(self.limits)?;
        #[expect(clippy::disallowed_methods, reason = "it has its limits")]
        DynamicImage::from_decoder(self.decoder)
    }
}

#[cfg(test)]
#[path = "picture_file_tests.rs"]
pub(crate) mod tests;
