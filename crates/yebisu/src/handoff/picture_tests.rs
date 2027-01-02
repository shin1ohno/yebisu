//! A picture that was cut off anywhere is refused, or nothing that is pasted
//! of it was lost (a second picture of a GIF is never pasted).
use crate::handoff::{Payload, Prepared, prepare};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, RgbImage};

/// 24 by 16 pixels of noise in kinds that the image crate cannot write: a
/// JPEG that arrives in several scans, and a WebP that loses detail.
const SCANS: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDABsSFBcUERsXFhceHBsgKEIrKCUlKFE6PTBCYFVlZF9VXVtqeJmBanGQc1tdhbWGkJ6jq62rZ4C8ybqmx5moq6T/2wBDARweHigjKE4rK06kbl1upKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKSkpKT/wgARCAAQABgDASIAAhEBAxEB/8QAFgABAQEAAAAAAAAAAAAAAAAAAAIB/8QAFQEBAQAAAAAAAAAAAAAAAAAAAQL/2gAMAwEAAhADEAAAAZrQahb/AP/EABgQAAMBAQAAAAAAAAAAAAAAAAABETFB/9oACAEBAAEFAuWmmDGqf//EABcRAQADAAAAAAAAAAAAAAAAAAABEUH/2gAIAQMBAT8BVOP/xAAWEQEBAQAAAAAAAAAAAAAAAAAAAWH/2gAIAQIBAT8BTH//xAAZEAADAAMAAAAAAAAAAAAAAAAAARAxQVH/2gAIAQEABj8CHqYi6f/EAB0QAAICAgMBAAAAAAAAAAAAAAERACExYUFRcbH/2gAIAQEAAT8h0S3Gs9BwhkOpndmhsTMECvscYIOZ/9oADAMBAAIAAwAAABDMD//EABgRAAMBAQAAAAAAAAAAAAAAAAABESFB/9oACAEDAQE/EG7wU8H/xAAYEQADAQEAAAAAAAAAAAAAAAAAASERwf/aAAgBAgEBPxDdcFldP//EAB4QAAICAgMBAQAAAAAAAAAAAAERIUEAMVFhkdHw/9oACAEBAAE/EBUyYwTCvd/OnhUTBlAsBc2YF4cQSGg2EW48fRxBqp0gPoQXA/QUceyBA6U7k1g0CA0xDfvuf//Z";
const LOSSY: &str = "UklGRj4BAABXRUJQVlA4IDIBAADQBgCdASoYABAAPu1iqU2ppaOiMAgBMB2JbACdMoMYJnA0wDeGF+BhIHqGZmPo3pM/V2M/7Qiz7BpsB5wjlOgA9pllgFIqY4+Ew1H6QlEW+cF1zX+y0ccO7nlLpOA6ZISfkz7vNEiozEU68yi6gXxFmscItvffEEDdtIrKqiaNL+MiqHaJXghMb6wPwt3GfzT23qC+jxIxK46J1RXxFfojTtWeWSexI7GrKYDW0yyLdWoglvW5HH2hhXlsQi5+N271XZxLMKfY24nZ81FT37iip9/cJHf/GL/6WIToHpuTtF0yGX6d1+Z58m295+4cfngTVBAh2aTK1JweJ7z/k30h0G+nUiT81vKbPLa/YFOcb2nnW1f/XX5fTM2nQ9xfn4/6X4Dmnrh+kzr1kcG5bP/AAAA=";

fn noise() -> DynamicImage {
    let mut state = 7_u32;
    RgbImage::from_fn(24, 16, |_, _| {
        image::Rgb([0; 3].map(|_: u8| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        }))
    })
    .into()
}

fn encoded(format: ImageFormat) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    noise()
        .write_to(&mut bytes, format)
        .unwrap_or_else(|e| panic!("{format:?}: {e}"));
    bytes.into_inner()
}

/// What would be sent, or `None` for a refused paste.
fn pasted(bytes: &[u8]) -> Option<Vec<u8>> {
    match prepare(Payload::Image(bytes.to_vec()), 1 << 20) {
        Ok(Prepared::Image(png)) => Some(png),
        Ok(Prepared::Text(text)) => panic!("text {text:?}"),
        Err(_) => None,
    }
}

/// The JPEG with a preview of its own in the metadata, as a camera writes it.
fn with_a_preview(jpeg: &[u8]) -> Vec<u8> {
    let mut segment = b"Exif\0\0".to_vec();
    segment.extend_from_slice(jpeg);
    let length = u16::try_from(segment.len() + 2).unwrap_or_else(|e| panic!("{e}"));
    let mut bytes = jpeg[..2].to_vec();
    bytes.extend([0xff, 0xe1]);
    bytes.extend(length.to_be_bytes());
    bytes.extend(segment);
    bytes.extend_from_slice(&jpeg[2..]);
    bytes
}

#[test]
fn a_picture_cut_off_anywhere_is_never_pasted_with_a_part_missing() {
    let plain = |text| STANDARD.decode(text).unwrap_or_else(|e| panic!("{e}"));
    let jpeg = encoded(ImageFormat::Jpeg);
    for (name, whole) in [
        ("JPEG with a preview", with_a_preview(&jpeg)),
        ("JPEG", jpeg),
        ("JPEG in scans", plain(SCANS)),
        ("PNG", encoded(ImageFormat::Png)),
        ("GIF", encoded(ImageFormat::Gif)),
        ("WebP", encoded(ImageFormat::WebP)),
        ("lossy WebP", plain(LOSSY)),
    ] {
        let good = pasted(&whole);
        assert!(good.is_some(), "{name}: the whole picture is refused");
        let wrong: Vec<usize> = (1..whole.len())
            .filter(|&length| {
                let cut = pasted(&whole[..length]);
                cut.is_some() && cut != good
            })
            .collect();
        assert!(
            wrong.is_empty(),
            "{name} of {} bytes: pasted with a part missing after {wrong:?}",
            whole.len()
        );
    }
}

/// What a camera or an editor adds around the picture does not refuse it.
#[test]
fn a_whole_jpeg_is_pasted_whatever_lies_around_its_data() {
    let jpeg = encoded(ImageFormat::Jpeg);
    let good = pasted(&jpeg);
    let mut followed = jpeg.clone();
    followed.extend_from_slice(b"\xff\xd8 a second picture that is cut off");
    let mut filled = jpeg[..jpeg.len() - 2].to_vec();
    filled.extend([0xff; 5]);
    filled.push(0xd9);
    for (name, bytes) in [
        ("data after the end", followed),
        ("fill bytes before the end marker", filled),
        ("a preview", with_a_preview(&jpeg)),
    ] {
        assert!(pasted(&bytes) == good, "{name}");
    }
}

/// Of the formats the app reads only PNG has checksums. Damage that changes
/// what would be pasted refuses it, wherever it lies.
#[test]
fn a_damaged_png_is_never_pasted_with_other_pixels() {
    let whole = encoded(ImageFormat::Png);
    let good = pasted(&whole);
    let wrong: Vec<usize> = (0..whole.len())
        .filter(|&at| {
            let mut damaged = whole.clone();
            damaged[at] ^= 0x10;
            let damaged = pasted(&damaged);
            damaged.is_some() && damaged != good
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} bytes: pasted with a changed byte {wrong:?}",
        whole.len()
    );
}
