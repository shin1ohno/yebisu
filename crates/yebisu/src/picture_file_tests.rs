use super::*;
use image::RgbImage;
use std::error::Error;

type Outcome = Result<(), Box<dyn Error>>;

/// For every test that needs the picture of a file.
pub(crate) fn unpacked(bytes: &[u8]) -> ImageResult<DynamicImage> {
    PictureFile::open(bytes, KINDS, u32::MAX, u64::MAX).and_then(PictureFile::picture)
}

const BYTES: u64 = 40 * 30 * 3;

fn packed(kind: ImageFormat) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut file = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::new(40, 30)).write_to(&mut file, kind)?;
    Ok(file.into_inner())
}

#[test]
fn the_picture_and_what_is_kept_beside_it_share_the_room() -> Outcome {
    for (kind, room) in [
        (ImageFormat::Png, BYTES + BESIDE),
        (ImageFormat::Jpeg, BYTES),
        (ImageFormat::WebP, BYTES),
    ] {
        let bytes = packed(kind)?;
        let file = PictureFile::open(&bytes, KINDS, 40, room)?;
        assert_eq!((file.kind(), file.size()), (kind, (40, 30)));
        assert_eq!(file.picture()?.width(), 40);
        let file = PictureFile::open(&bytes, KINDS, 40, room - 1)?;
        assert!(file.picture().is_err(), "{kind:?}");
        assert!(PictureFile::open(&bytes, KINDS, 39, room).is_err());
    }
    Ok(())
}

#[test]
fn only_the_kinds_that_are_meant_are_opened() -> Outcome {
    let jpeg = packed(ImageFormat::Jpeg)?;
    assert!(PictureFile::open(&jpeg, &[ImageFormat::Png], 40, u64::MAX).is_err());
    // The crate reads this one, because another crate turns it on.
    let bmp = packed(ImageFormat::Bmp)?;
    let whole = PictureFile::open(&bmp, &[ImageFormat::Bmp], 40, u64::MAX)?;
    assert_eq!(whole.size(), (40, 30));
    assert!(PictureFile::open(&bmp, KINDS, 40, u64::MAX).is_err());
    assert!(PictureFile::open(b"", KINDS, 40, u64::MAX).is_err());
    Ok(())
}
