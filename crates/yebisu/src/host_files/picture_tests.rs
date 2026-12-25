use super::{Picture, Refused};
use image::{ExtendedColorType, ImageEncoder as _, codecs::png::PngEncoder};

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let pixels = [200, 100, 50, 255].repeat((width * height) as usize);
    PngEncoder::new(&mut bytes)
        .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
        .unwrap_or_else(|e| panic!("{e}"));
    bytes
}

fn picture(bytes: &[u8]) -> Picture {
    match Picture::read(bytes) {
        Some(Ok(picture)) => picture,
        other => panic!("{other:?}"),
    }
}

#[test]
fn issue_91_a_picture_is_fitted_and_never_enlarged() {
    let wide = picture(&png(2000, 1000));
    assert_eq!(wide.fitted((600., 600.)), (600., 300.));
    assert_eq!(wide.fitted((600., 100.)), (200., 100.));
    assert_eq!(wide.fitted((0., 0.)), (0., 0.));
    assert_eq!(picture(&png(10, 20)).fitted((600., 600.)), (10., 20.));
    assert_eq!(
        wide.image.as_bytes(0).map(|bytes| &bytes[..4]),
        Some(&[50, 100, 200, 255][..])
    );
}

/// A photo held sideways is shown upright, as its camera says.
#[test]
fn issue_91_a_photo_is_shown_upright() {
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut bytes);
    // Little endian, one entry: orientation (0x112), a short, 6.
    let turned = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    encoder
        .set_exif_metadata(turned.to_vec())
        .unwrap_or_else(|e| panic!("{e}"));
    encoder
        .write_image(&[9; 40 * 20 * 3], 40, 20, ExtendedColorType::Rgb8)
        .unwrap_or_else(|e| panic!("{e}"));
    let photo = picture(&bytes);
    assert_eq!((photo.width, photo.height), (20, 40));
}

/// A file of a few bytes that names a size of 60,000 by 60,000 is refused
/// by its head, before a pixel is decoded or a byte allocated for one.
#[test]
fn issue_91_a_small_file_cannot_ask_for_a_huge_picture() {
    let mut bomb = png(1, 1);
    bomb[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
    let crc = crc32(&bomb[12..29]);
    bomb[29..33].copy_from_slice(&crc.to_be_bytes());
    let start = std::time::Instant::now();
    let refused = Picture::read(&bomb).map(|read| read.map(|_| ()));
    let huge = Refused::TooLarge {
        width: 60_000,
        height: 60_000,
    };
    assert_eq!(refused, Some(Err(huge)));
    assert!(start.elapsed() < std::time::Duration::from_secs(1));
}

#[test]
fn a_cut_or_unknown_picture_is_told_apart() {
    let whole = png(64, 64);
    let cut = Picture::read(&whole[..60]).map(|read| read.map(|_| ()));
    assert_eq!(cut, Some(Err(Refused::Damaged)));
    assert!(Picture::read(b"<svg></svg>").is_none());
    assert!(Picture::read(b"").is_none());
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0_u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}
