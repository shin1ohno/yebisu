//! Pictures on their way to a host: decoded with limits, turned upright, and
//! written again. Writing them again also leaves the place and the camera of a
//! photo behind.
use super::{IMAGE_LIMIT, PIXEL_LIMIT};
use image::{DynamicImage, ImageDecoder, ImageFormat, imageops::FilterType};
use std::{io::Cursor, sync::Arc};
use yebisu_parity::compose::AttachFailure;

/// The most bytes of a photo for a Herdr 1 host. Herdr 2 takes less
/// (`CORE_IMAGE_LIMIT`). The agents' own limit for a picture is near this.
pub(crate) const FILE_LIMIT: usize = 5 * 1024 * 1024;
const DECODE_LIMIT: u64 = 256 * 1024 * 1024;
/// How far into an HEIC file its sizes are looked for.
const HEIC_HEAD: usize = 1024 * 1024;
/// The longer side of the small picture in the compose sheet, in pixels.
const THUMBNAIL: u32 = 192;

/// Why a picture could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    TooManyBytes,
    Format,
    Invalid,
    TooManyPixels,
    Decode,
}

impl Refused {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::TooManyBytes => "image exceeds 128 MiB",
            Self::Format => "image format",
            Self::Invalid => "invalid image",
            Self::TooManyPixels => "image exceeds 64 Mi pixels",
            Self::Decode => "image decode",
        }
    }
}

impl From<Refused> for AttachFailure {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::TooManyBytes | Refused::TooManyPixels => Self::TooLarge,
            Refused::Format => Self::Unsupported,
            Refused::Invalid | Refused::Decode => Self::Unreadable,
        }
    }
}

/// Whether these first bytes of a file are of an HEIC or HEIF picture.
pub(super) fn is_heic(head: &[u8]) -> bool {
    const BRANDS: [&[u8]; 8] = [
        b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1",
    ];
    head.get(4..8) == Some(b"ftyp") && head.get(8..12).is_some_and(|brand| BRANDS.contains(&brand))
}

/// The most pixels that an HEIC file says it has, from the `ispe` boxes
/// before its picture data. A file of a few bytes can say anything.
fn heic_pixels(bytes: &[u8]) -> u64 {
    let end = memchr::memmem::find(bytes, b"mdat").unwrap_or(bytes.len());
    let head = &bytes[..end.min(HEIC_HEAD)];
    let side = |at: usize| {
        head.get(at..at + 4)
            .and_then(|side| side.try_into().ok())
            .map_or(0, |side| u64::from(u32::from_be_bytes(side)))
    };
    memchr::memmem::find_iter(head, b"ispe")
        // The name, the version, the width, the height.
        .map(|at| side(at + 8).saturating_mul(side(at + 12)))
        .max()
        .unwrap_or(0)
}

/// An HEIC picture as a JPEG, by the system: the `image` crate has no decoder.
fn heic_as_jpeg(bytes: &[u8]) -> Result<Vec<u8>, Refused> {
    if heic_pixels(bytes) > PIXEL_LIMIT {
        return Err(Refused::TooManyPixels);
    }
    #[cfg(test)]
    if let Some(system) = HEIC_DECODER.with(std::cell::Cell::get) {
        return system(bytes);
    }
    #[cfg(target_os = "ios")]
    {
        use yebisu_native::photos::PhotoFailure;
        yebisu_native::copied::jpeg(bytes, PIXEL_LIMIT, IMAGE_LIMIT).map_err(
            |failure| match failure {
                PhotoFailure::TooLarge => Refused::TooManyPixels,
                PhotoFailure::Unsupported => Refused::Invalid,
                PhotoFailure::Unreadable => Refused::Decode,
            },
        )
    }
    #[cfg(not(target_os = "ios"))]
    Err(Refused::Format)
}

/// Stands for the iPad's own decoder in host tests.
#[cfg(test)]
pub(crate) type HeicDecoder = fn(&[u8]) -> Result<Vec<u8>, Refused>;
#[cfg(test)]
thread_local! { pub(crate) static HEIC_DECODER: std::cell::Cell<Option<HeicDecoder>> = const { std::cell::Cell::new(None) }; }

/// The picture as a PNG of at most `limit` bytes, smaller until it fits.
pub(super) fn png(bytes: Vec<u8>, limit: usize) -> Result<Vec<u8>, &'static str> {
    let (mut image, _) = decode(bytes).map_err(Refused::text)?;
    loop {
        let mut out = Cursor::new(Vec::new());
        image
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|_| "image encode")?;
        let bytes = out.into_inner();
        if bytes.len() <= limit {
            return Ok(bytes);
        }
        let w = (image.width() / 2).max(1);
        let h = (image.height() / 2).max(1);
        if w == 1 && h == 1 {
            return Err("image cannot fit wire limit");
        }
        image = image.resize(w, h, FilterType::Triangle);
    }
}

/// The picture as a person sees it, and the format that it came in.
pub(super) fn decode(mut bytes: Vec<u8>) -> Result<(DynamicImage, Option<ImageFormat>), Refused> {
    if bytes.len() > IMAGE_LIMIT {
        return Err(Refused::TooManyBytes);
    }
    if is_heic(&bytes) {
        bytes = heic_as_jpeg(&bytes)?;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| Refused::Format)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(DECODE_LIMIT);
    reader.limits(limits);
    let format = reader.format();
    if format.is_none() {
        return Err(Refused::Format);
    }
    let mut decoder = reader.into_decoder().map_err(|_| Refused::Invalid)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > PIXEL_LIMIT {
        return Err(Refused::TooManyPixels);
    }
    // The TIFF decoder checks its own memory, not the buffer it is given.
    if format == Some(ImageFormat::Tiff) && decoder.total_bytes() > DECODE_LIMIT {
        return Err(Refused::TooManyPixels);
    }
    // A camera stores the picture as the sensor saw it and says in EXIF how to
    // turn it. The written file has no EXIF, so turn the pixels.
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| Refused::Decode)?;
    image.apply_orientation(orientation);
    Ok((image, format))
}

/// A photo of a message, ready to upload.
#[derive(Clone)]
pub(crate) struct Photo {
    pub bytes: Arc<Vec<u8>>,
    /// `png` or `jpg`.
    pub extension: &'static str,
    pub width: u32,
    pub height: u32,
    /// What the sheet shows, in the order that GPUI draws.
    pub thumbnail: Arc<gpui::RenderImage>,
}

/// Makes a photo of at most `limit` bytes. A screenshot stays exact as PNG
/// when it fits; everything else is a JPEG, smaller until it fits.
pub(crate) fn photo(bytes: Vec<u8>, limit: usize) -> Result<Photo, AttachFailure> {
    let (mut image, format) = decode(bytes)?;
    let small = image.thumbnail(THUMBNAIL, THUMBNAIL).to_rgba8();
    let thumbnail = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
        crate::terminal_painter::fit_bgra(small),
    )]));
    let ready = |bytes: Vec<u8>, extension, image: &DynamicImage| Photo {
        bytes: Arc::new(bytes),
        extension,
        width: image.width(),
        height: image.height(),
        thumbnail: thumbnail.clone(),
    };
    if format != Some(ImageFormat::Jpeg) {
        let mut out = Cursor::new(Vec::new());
        image
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|_| AttachFailure::Unreadable)?;
        if out.get_ref().len() <= limit {
            return Ok(ready(out.into_inner(), "png", &image));
        }
    }
    image = DynamicImage::ImageRgb8(on_white(&image));
    loop {
        for quality in [85, 75] {
            let mut out = Vec::new();
            image
                .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut out, quality,
                ))
                .map_err(|_| AttachFailure::Unreadable)?;
            if out.len() <= limit {
                return Ok(ready(out, "jpg", &image));
            }
        }
        let (width, height) = (image.width() / 4 * 3, image.height() / 4 * 3);
        if width == 0 || height == 0 {
            return Err(AttachFailure::TooLarge);
        }
        image = image.resize_exact(width, height, FilterType::Triangle);
    }
}

/// JPEG has no transparency: clear parts become white, as on a page.
fn on_white(image: &DynamicImage) -> image::RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let source = image.to_rgba8();
    image::RgbImage::from_fn(source.width(), source.height(), |x, y| {
        let image::Rgba([r, g, b, alpha]) = *source.get_pixel(x, y);
        let over = |channel: u8| {
            let alpha = u32::from(alpha);
            let mixed = (u32::from(channel) * alpha + 255 * (255 - alpha)) / 255;
            u8::try_from(mixed).unwrap_or(u8::MAX)
        };
        image::Rgb([over(r), over(g), over(b)])
    })
}

#[cfg(test)]
#[path = "handoff_image_tests.rs"]
mod tests;
