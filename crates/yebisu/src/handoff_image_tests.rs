//! What a photo becomes before it goes to a host.
use super::*;
use crate::clipboard_file::tests::{heic, picture};
use image::{Rgb, RgbImage, Rgba, RgbaImage};

fn encoded(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, format)
        .unwrap_or_else(|error| panic!("{error}"));
    out.into_inner()
}

fn made(bytes: Vec<u8>, limit: usize) -> Photo {
    photo(bytes, limit).unwrap_or_else(|error| panic!("{error}"))
}

fn read(photo: &Photo) -> DynamicImage {
    image::load_from_memory(&photo.bytes).unwrap_or_else(|error| panic!("{error}"))
}

/// Pixels that no format can make small.
fn noise(width: u32, height: u32) -> DynamicImage {
    let mut state = 1_u32;
    DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [a, b, c, _] = state.to_le_bytes();
        Rgb([a, b, c])
    }))
}

#[test]
fn a_screenshot_stays_exact_and_a_photo_stays_a_jpeg() {
    let picture = DynamicImage::ImageRgb8(RgbImage::from_fn(300, 200, |x, _| {
        Rgb(if x % 2 == 0 { [0; 3] } else { [255; 3] })
    }));
    let shot = made(encoded(&picture, ImageFormat::Png), FILE_LIMIT);
    assert_eq!(shot.extension, "png");
    assert_eq!(read(&shot).to_rgb8(), picture.to_rgb8());
    for format in [ImageFormat::Gif, ImageFormat::WebP] {
        assert_eq!(made(encoded(&picture, format), FILE_LIMIT).extension, "png");
    }
    let camera = made(encoded(&picture, ImageFormat::Jpeg), FILE_LIMIT);
    assert_eq!(camera.extension, "jpg");
    assert_eq!((camera.width, camera.height), (300, 200));
    assert_eq!(read(&camera).width(), 300);
}

#[test]
fn a_photo_gets_smaller_until_it_fits_and_keeps_its_shape() {
    let photo = made(encoded(&noise(1200, 800), ImageFormat::Png), 200_000);
    assert!(photo.bytes.len() <= 200_000);
    assert_eq!(photo.extension, "jpg");
    let seen = read(&photo);
    assert_eq!((seen.width(), seen.height()), (photo.width, photo.height));
    assert!(seen.width() < 1200);
    let ratio = f64::from(seen.width()) / f64::from(seen.height());
    assert!((ratio - 1.5).abs() < 0.02, "{ratio}");
    assert_eq!(
        photo_error(encoded(&noise(4, 4), ImageFormat::Png), 10),
        AttachFailure::TooLarge
    );
}

fn photo_error(bytes: Vec<u8>, limit: usize) -> AttachFailure {
    match photo(bytes, limit) {
        Ok(_) => panic!("it was accepted"),
        Err(failure) => failure,
    }
}

#[test]
fn clear_parts_become_white_when_a_png_does_not_fit() {
    let mut picture = noise(64, 64).to_rgba8();
    for (x, _, pixel) in picture.enumerate_pixels_mut() {
        if x < 32 {
            *pixel = Rgba([0, 0, 0, 0]);
        }
    }
    let photo = made(
        encoded(&DynamicImage::ImageRgba8(picture), ImageFormat::Png),
        5_000,
    );
    assert_eq!(photo.extension, "jpg");
    let Rgb(corner) = *read(&photo).to_rgb8().get_pixel(2, 2);
    assert!(corner.iter().all(|channel| *channel > 230), "{corner:?}");
}

#[test]
fn a_file_that_is_no_picture_says_so() {
    assert_eq!(
        photo_error(b"%PDF-1.7".to_vec(), FILE_LIMIT),
        AttachFailure::Unsupported
    );
    assert_eq!(
        photo_error(Vec::new(), FILE_LIMIT),
        AttachFailure::Unsupported
    );
    let mut broken = encoded(&noise(64, 64), ImageFormat::Png);
    broken.truncate(broken.len() / 2);
    assert_eq!(photo_error(broken, FILE_LIMIT), AttachFailure::Unreadable);
}

#[test]
fn the_small_picture_keeps_the_shape_of_the_photo() {
    for (width, height) in [(660, 1480), (1480, 660)] {
        let picture = DynamicImage::ImageRgba8(RgbaImage::new(width, height));
        let photo = made(encoded(&picture, ImageFormat::Png), FILE_LIMIT);
        let small = photo.thumbnail.size(0);
        let (w, h) = (i32::from(small.width), i32::from(small.height));
        assert!(w.max(h) <= 192, "{w}x{h}");
        let error = f64::from(w) / f64::from(h) - f64::from(width) / f64::from(height);
        assert!(error.abs() < 0.03, "{w}x{h}");
    }
}

/// A little-endian TIFF directory of an RGB picture with no picture data.
fn tiff_header(side: u32, bits: u16, format: u16) -> Vec<u8> {
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    let entries: [(u16, u16, u32, u32); 9] = [
        (256, 4, 1, side),
        (257, 4, 1, side),
        (258, 3, 1, u32::from(bits)),
        (259, 3, 1, 1),
        (262, 3, 1, 1),
        (273, 4, 1, 8),
        (277, 3, 1, 1),
        (279, 4, 1, 4),
        (339, 3, 1, u32::from(format)),
    ];
    out.extend_from_slice(&9_u16.to_le_bytes());
    for (tag, kind, count, value) in entries {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[0; 4]);
    out
}

#[test]
fn issue_47_a_tiff_becomes_a_png() {
    let sent = png(picture(ImageFormat::Tiff), FILE_LIMIT).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(image::guess_format(&sent).ok(), Some(ImageFormat::Png));
    let photo = made(picture(ImageFormat::Tiff), FILE_LIMIT);
    assert_eq!((photo.extension, photo.width), ("png", 24));
}

/// Cameras and scanners say in the TIFF itself how to turn the picture.
#[test]
fn issue_47_a_turned_tiff_is_sent_upright() {
    let mut turned = tiff_header(2, 8, 1);
    // One row of two pixels, black and white, to turn by 90 degrees.
    let at = |tag: u16| {
        10 + 12
            * [256, 257, 258, 259, 262, 273]
                .iter()
                .position(|t| *t == tag)
                .unwrap_or(0)
    };
    turned[at(257) + 8] = 1;
    turned[at(273) + 8] = u8::try_from(turned.len()).unwrap_or_default();
    // The entry of SamplesPerPixel (277, always 1 here) becomes Orientation.
    let entry = 10 + 12 * 6;
    turned[entry..entry + 2].copy_from_slice(&274_u16.to_le_bytes());
    turned[entry + 8] = 6;
    turned[10 + 12 * 7 + 8] = 2;
    turned.extend_from_slice(&[0, 255]);
    // Tags stand in order: 274 comes after 273.
    let sent = png(turned, FILE_LIMIT).unwrap_or_else(|e| panic!("{e}"));
    let sent = image::load_from_memory(&sent).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.to_luma8().dimensions(), (1, 2));
    assert_eq!(sent.to_luma8().into_raw(), [0, 255]);
}

/// A photo of an iPhone is a grid of tiles: each says its size, and one box
/// says the size of all.
#[test]
fn the_largest_size_in_an_heic_counts_and_picture_data_does_not() {
    let sides = |width: u32, height: u32| {
        let mut one = b"ispe\0\0\0\0".to_vec();
        one.extend_from_slice(&width.to_be_bytes());
        one.extend_from_slice(&height.to_be_bytes());
        one
    };
    let mut head = b"\0\0\0\x18ftypheic".to_vec();
    head.extend(sides(512, 512));
    head.extend(sides(8064, 6048));
    head.extend(sides(320, 240));
    assert_eq!(heic_pixels(&head), 8064 * 6048);
    head.extend_from_slice(b"mdat");
    head.extend(sides(60_000, 60_000));
    assert_eq!(heic_pixels(&head), 8064 * 6048);
    // Cut in the middle of a size.
    assert_eq!(heic_pixels(b"\0\0\0\x18ftypheicispe\0\0\0\0\0\0"), 0);
}

#[test]
fn a_small_file_of_a_huge_picture_is_refused_before_it_is_decoded() {
    let header = tiff_header(8193, 8, 1);
    assert!(header.len() < 200);
    assert_eq!(decode(header).err(), Some(Refused::TooManyPixels));
    HEIC_DECODER.with(|slot| slot.set(Some(|_| panic!("the system decoded it"))));
    assert_eq!(decode(heic(8193, 8193)).err(), Some(Refused::TooManyPixels));
    assert_eq!(
        decode(heic(u32::MAX, u32::MAX)).err(),
        Some(Refused::TooManyPixels)
    );
    HEIC_DECODER.with(|slot| slot.set(None));
}

#[test]
fn issue_47_an_heic_goes_through_the_systems_decoder_and_becomes_a_png() {
    assert_eq!(
        decode(heic(24, 32)).err(),
        Some(Refused::Format),
        "no decoder"
    );
    HEIC_DECODER.with(|slot| slot.set(Some(|_| Ok(picture(ImageFormat::Jpeg)))));
    let sent = png(heic(24, 32), FILE_LIMIT).unwrap_or_else(|e| panic!("{e}"));
    HEIC_DECODER.with(|slot| slot.set(None));
    assert_eq!(image::guess_format(&sent).ok(), Some(ImageFormat::Png));
    let sent = image::load_from_memory(&sent).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((sent.width(), sent.height()), (24, 32));
}

/// Few enough pixels, but with 16 bits a channel too many bytes.
#[test]
fn a_tiff_of_too_many_bytes_is_refused_before_it_is_decoded() {
    let mut header = tiff_header(8000, 16, 1);
    // Three channels: RGB, and the bits of each stand behind the directory.
    let bits = u32::try_from(header.len()).unwrap_or_default();
    let entry = |index: usize| 10 + 12 * index;
    header[entry(2) + 4] = 3;
    header[entry(2) + 8..entry(2) + 12].copy_from_slice(&bits.to_le_bytes());
    header[entry(4) + 8] = 2;
    header[entry(6) + 8] = 3;
    for _ in 0..3 {
        header.extend_from_slice(&16_u16.to_le_bytes());
    }
    assert_eq!(decode(header).err(), Some(Refused::TooManyPixels));
}
