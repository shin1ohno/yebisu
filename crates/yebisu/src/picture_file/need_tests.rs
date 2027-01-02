use super::{super::forms::*, *};
use image::{DynamicImage, RgbImage};
use std::{error::Error, io::Cursor};

type Outcome = Result<(), Box<dyn Error>>;

const SIZE: (u32, u32) = (100, 60);
const THREE: &[(u32, u32)] = &[(1, 1); 3];
const HALF: &[(u32, u32)] = &[(2, 2), (1, 1), (1, 1)];
const WHOLE: &[&[usize]] = &[&[0, 1, 2]];
const APART: &[&[usize]] = &[&[0], &[1], &[2]];

/// A JPEG of 104 by 64 dots in whole blocks, or 112 by 64 where two lie in one.
#[test]
fn only_what_has_to_wait_is_kept_of_a_jpeg() {
    let waits = |frame, colours, scans| {
        waiting_samples(
            &Jpeg {
                frame,
                colours,
                scans,
            }
            .file(SIZE),
        )
    };
    assert_eq!(waits(0xc0, THREE, WHOLE), Some(0));
    assert_eq!(waits(0xc1, HALF, WHOLE), Some(0));
    assert_eq!(waits(0xc0, &[(1, 1)], &[&[0]]), Some(0));
    assert_eq!(waits(0xc0, THREE, APART), Some(3 * 104 * 64));
    assert_eq!(waits(0xc0, THREE, &[&[0, 1], &[2]]), Some(3 * 104 * 64));
    assert_eq!(waits(0xc2, THREE, WHOLE), Some(3 * 104 * 64));
    assert_eq!(waits(0xc2, HALF, WHOLE), Some(112 * 64 * 3 / 2));
    let four = &[(1, 1); 4];
    assert_eq!(waits(0xc0, four, &[&[0], &[1, 2, 3]]), Some(4 * 104 * 64));
}

/// What the reader forgives is no head that this one understands, so all may wait.
#[test]
fn a_head_that_is_not_plain_counts_as_the_worst() {
    let plain = Jpeg {
        frame: 0xc0,
        colours: THREE,
        scans: WHOLE,
    };
    let with = |odd: &[u8]| plain.behind([&plain.head(SIZE), odd].concat(), SIZE);
    assert_eq!(waiting_samples(&with(&[])), Some(0));
    assert_eq!(
        waiting_samples(&with(&segment(0xe0, b"JFIF\0 and more"))),
        Some(0)
    );
    let other = segment(0xda, &[1, 1, 0, 0, 63, 0]);
    assert_eq!(waiting_samples(&with(&segment(0xfe, &other))), Some(0));
    for odd in [
        &[0xff][..],
        &[0xff, 0],
        &[7],
        // The reader takes one byte more of it.
        &segment(0xe0, &[1, 2, 3, 4]),
        &segment(0xd0, &[1, 2]),
        &[0xff, 0xfe, 0, 1],
        &[0xff, 0xfe, 0xff, 0xff],
    ] {
        let file = with(odd);
        assert_eq!(waiting_samples(&file), None, "{odd:x?}");
        let most = of_picture(ImageFormat::Jpeg, SIZE, 18_000, &file);
        assert_eq!(most, 18_000 + 2 * 4 * 131 * 91 + ROW * 100, "{odd:x?}");
    }
    for cut in [0, 2, 3, 80, 120] {
        let file = plain.file(SIZE);
        assert_eq!(waiting_samples(file.get(..cut).unwrap_or_default()), None);
    }
}

/// Files that other programs write have such a head.
#[test]
fn ordinary_files_need_no_more_than_their_picture() -> Outcome {
    let dots = 100 * 60;
    for (kind, beside) in [
        (ImageFormat::Jpeg, 0),
        (ImageFormat::Png, 0),
        (ImageFormat::Gif, dots),
        (ImageFormat::WebP, 8 * dots),
    ] {
        let mut file = Cursor::new(Vec::new());
        let picture = DynamicImage::ImageRgb8(RgbImage::new(100, 60));
        picture.write_to(&mut file, kind)?;
        let need = of_picture(kind, SIZE, 3 * dots, file.get_ref());
        assert_eq!(need, 3 * dots + beside + ROW * 100, "{kind:?}");
    }
    Ok(())
}

/// Twice what stands in a text, and only the largest of a WebP.
#[test]
fn parts_of_a_file_count_by_what_is_kept_of_them() {
    let png = Png {
        colours: 2,
        bits: 8,
        passes: false,
    };
    let need = |parts: &[u8]| of_parts(ImageFormat::Png, &png.file(SIZE, parts));
    assert_eq!(need(&part(b"gAMA", &[0, 0, 0, 1])), 0);
    for name in [b"tEXt", b"zTXt", b"iTXt", b"eXIf"] {
        assert_eq!(need(&part(name, &[1; 90])), PART + 180);
    }
    // It says more than there is.
    let lie = [&[0xff; 4][..], b"tEXt"].concat();
    let file = png.file(SIZE, &lie);
    assert_eq!(
        of_parts(ImageFormat::Png, &file),
        PART + 2 * file.len() as u64
    );

    let pieces = [
        segment(0xe1, b"a"),
        segment(0xe2, b"b"),
        segment(0xfe, b"c"),
    ]
    .concat();
    assert_eq!(of_parts(ImageFormat::Jpeg, &pieces), 2 * PART);

    let webp = webp(&[
        (b"VP8L", &[0; 30]),
        (b"ALPH", &[0; 50]),
        (b"VP8 ", &[0; 90]),
    ]);
    assert_eq!(of_parts(ImageFormat::WebP, &webp), 50 * TABLES);
    assert_eq!(of_parts(ImageFormat::Gif, &webp), 0);
}
