//! A camera saves the picture as the sensor saw it and notes in EXIF how to
//! turn it. A host reads the pixels only, so yebisu turns them before it sends.
use super::*;
use image::{DynamicImage, Rgb, RgbImage};

fn failed(error: impl std::fmt::Display) -> crate::Error {
    crate::Error::Ssh(error.to_string())
}

/// A JPEG with a red left half, 64x32 as stored, and `orientation` in EXIF.
fn camera_photo(orientation: u8) -> crate::Result<Vec<u8>> {
    let mut plain = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_fn(64, 32, |x, _| {
        Rgb(if x < 32 { [250, 0, 0] } else { [0, 0, 250] })
    }))
    .write_to(&mut plain, image::ImageFormat::Jpeg)
    .map_err(failed)?;
    let plain = plain.into_inner();
    // One little-endian TIFF directory with the one entry 0x0112, a SHORT.
    let mut exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend_from_slice(&[orientation, 0, 0, 0, 0, 0, 0, 0]);
    let length = u16::try_from(exif.len() + 2).map_err(failed)?;
    let mut photo = plain[..2].to_vec();
    photo.extend_from_slice(&[0xff, 0xe1]);
    photo.extend_from_slice(&length.to_be_bytes());
    photo.extend_from_slice(&exif);
    photo.extend_from_slice(&plain[2..]);
    Ok(photo)
}

fn sent(photo: Vec<u8>) -> crate::Result<RgbImage> {
    let Prepared::Image(bytes) = prepare(Payload::Image(photo), CORE_IMAGE_LIMIT)? else {
        panic!("expected an image");
    };
    Ok(image::load_from_memory(&bytes).map_err(failed)?.to_rgb8())
}

fn red(image: &RgbImage, x: u32, y: u32) -> bool {
    let Rgb([r, _, b]) = *image.get_pixel(x, y);
    r > 180 && b < 80
}

#[test]
fn a_portrait_photo_is_sent_upright() -> crate::Result<()> {
    // 6: held upright, so the stored left edge is the top of the scene.
    let image = sent(camera_photo(6)?)?;
    assert_eq!(image.dimensions(), (32, 64));
    assert!(red(&image, 16, 8), "the top is the stored left half");
    assert!(!red(&image, 16, 56));
    Ok(())
}

#[test]
fn every_exif_orientation_puts_the_stored_left_edge_where_it_belongs() -> crate::Result<()> {
    // The edge of the picture that is red after turning it.
    for (orientation, edge) in [
        (1, "left"),
        (2, "right"),
        (3, "right"),
        (4, "left"),
        (5, "top"),
        (6, "top"),
        (7, "bottom"),
        (8, "bottom"),
    ] {
        let image = sent(camera_photo(orientation)?)?;
        let (width, height) = image.dimensions();
        let found = [
            ("left", (2, height / 2)),
            ("right", (width - 3, height / 2)),
            ("top", (width / 2, 2)),
            ("bottom", (width / 2, height - 3)),
        ]
        .into_iter()
        .filter(|(_, (x, y))| red(&image, *x, *y))
        .map(|(name, _)| name)
        .collect::<Vec<_>>();
        assert!(found.contains(&edge), "{orientation}: {found:?}");
        assert_eq!(width < height, orientation >= 5, "{orientation}");
    }
    Ok(())
}

#[test]
fn a_photo_with_a_wrong_orientation_is_sent_as_it_is_stored() -> crate::Result<()> {
    for orientation in [0, 9, 255] {
        assert_eq!(sent(camera_photo(orientation)?)?.dimensions(), (64, 32));
    }
    Ok(())
}
