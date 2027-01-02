use super::*;
use crate::remote_scene::sheet::picture::MAX_SIDE;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn png(width: u32, height: u32) -> Outcome<Vec<u8>> {
    let mut picture = RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255]));
    picture.put_pixel(0, 0, Rgba([200, 100, 50, 128]));
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(picture).write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

fn part(offset: usize, total: usize, bytes: &[u8]) -> Part {
    Part {
        offset: offset as u64,
        total: total as u64,
        data: STANDARD.encode(bytes),
        error: String::new(),
    }
}

fn wanted() -> Picture {
    let mut picture = Picture::default();
    picture.want("/a.png".into());
    picture
}

fn offset(ask: Option<ClientControl>) -> Option<u64> {
    match ask {
        Some(ClientControl::Fetch { path, offset, .. }) if path == "/a.png" => Some(offset),
        _ => None,
    }
}

#[test]
fn a_file_comes_in_parts_one_after_the_other() {
    let mut picture = wanted();
    assert_eq!(offset(picture.next(1)), Some(0));
    assert_eq!(picture.next(2), None);
    assert!(picture.is_asked(1) && !picture.is_asked(2));
    assert_eq!(picture.put(&part(0, 5, b"abc")), None);
    assert_eq!(offset(picture.next(3)), Some(3));
    // The connection ends; what is here still counts.
    picture.lost();
    assert_eq!(offset(picture.next(4)), Some(3));
    picture.want("/a.png".into());
    assert!(picture.is_asked(4), "the same file again changes nothing");
    assert_eq!(picture.put(&part(3, 5, b"de")), Some(b"abcde".to_vec()));
    assert_eq!((picture.look(), picture.next(5)), (Look::Whole, None));
    picture.want("/b.png".into());
    assert_eq!(picture.look(), Look::Loading);
    picture.want(String::new());
    assert_eq!((picture.look(), picture.next(6)), (Look::None, None));
}

#[test]
fn a_part_that_cannot_be_right_ends_it() {
    let huge = MAX_BYTES + 1;
    let bad = [
        part(1, 5, b"abc"),
        part(0, 2, b"abc"),
        part(0, 5, b""),
        part(0, huge, b"abc"),
        Part {
            data: "not base64!".into(),
            ..part(0, 5, b"")
        },
        Part {
            error: "no such file".into(),
            ..part(0, 5, b"abc")
        },
    ];
    for part in bad {
        let mut picture = wanted();
        assert!(picture.next(1).is_some());
        assert_eq!(picture.put(&part), None, "{part:?}");
        assert_eq!((picture.look(), picture.next(2)), (Look::Broken, None));
        // Reading the entry again tries once more.
        picture.want("/a.png".into());
        assert_eq!(offset(picture.next(3)), Some(0));
    }
}

#[test]
fn a_picture_is_unpacked_in_the_order_of_gpui() -> Outcome {
    let pixels = unpack(&png(40, 30)?).ok_or("no picture")?;
    assert_eq!(pixels.dimensions(), (40, 30));
    assert_eq!(pixels.get_pixel(0, 0).0, [50, 100, 200, 128]);
    assert_eq!(pixels.get_pixel(9, 9).0, [30, 20, 10, 255]);
    Ok(())
}

#[test]
fn a_large_picture_shrinks_and_a_monstrous_one_is_refused() -> Outcome {
    let pixels = unpack(&png(4_000, 1_000)?).ok_or("no picture")?;
    assert_eq!(pixels.dimensions(), (1_600, 400));
    assert!(unpack(&png(MAX_SIDE + 1, 2)?).is_none());
    assert!(unpack(b"no picture at all").is_none());
    let whole = png(40, 30)?;
    assert!(unpack(whole.get(..whole.len() / 2).ok_or("short")?).is_none());
    Ok(())
}
