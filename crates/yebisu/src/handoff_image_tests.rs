//! What a photo becomes before it goes to a host.
use super::*;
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
