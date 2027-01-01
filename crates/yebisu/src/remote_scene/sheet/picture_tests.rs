use super::*;
use image::{DynamicImage, RgbImage};
use std::{error::Error, io::Cursor, sync::mpsc, time::Duration};

type Outcome = Result<(), Box<dyn Error>>;

pub(super) fn packed(
    width: u32,
    height: u32,
    format: ImageFormat,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut file = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::new(width, height)).write_to(&mut file, format)?;
    Ok(file.into_inner())
}

/// The same JPEG as one that comes in passes. Its data are none of such a file,
/// but its head says what the decoder makes room for.
fn in_passes(mut file: Vec<u8>) -> Result<Vec<u8>, Box<dyn Error>> {
    let head = file.windows(2).position(|two| two == [0xff, 0xc0]);
    *file.get_mut(head.ok_or("no head")? + 1).ok_or("short")? = 0xc2;
    Ok(file)
}

#[test]
fn what_a_decoder_keeps_for_itself_counts() -> Outcome {
    let jpeg = packed(5_000, 4_000, ImageFormat::Jpeg)?;
    assert!(unpack(&jpeg).is_some());
    let size = (5_000, 4_000);
    assert_eq!(room(ImageFormat::Jpeg, size, &jpeg), 0);
    let jpeg = in_passes(jpeg)?;
    assert!(room(ImageFormat::Jpeg, size, &jpeg) > MAX_ROOM);
    // A picture of a camera or of a large display still fits.
    assert!(room(ImageFormat::Jpeg, (4_032, 3_024), &jpeg) < MAX_ROOM);

    assert!(unpack(&packed(5_000, 4_000, ImageFormat::WebP)?).is_none());
    assert!(unpack(&packed(5_120, 2_880, ImageFormat::WebP)?).is_some());
    assert!(unpack(&packed(5_000, 4_000, ImageFormat::Png)?).is_some());
    Ok(())
}

/// Tables of a WebP have nothing to do with the size of the picture.
#[test]
fn a_small_picture_with_many_tables_is_refused() -> Outcome {
    let mut file = packed(4, 4, ImageFormat::WebP)?;
    assert!(unpack(&file).is_some());
    let at = file.windows(4).position(|name| name == b"VP8L");
    let at = at.ok_or("not without loss")? + 4;
    let coded = 1_u32 << 20;
    file.splice(at..at + 4, coded.to_le_bytes());
    file.resize(at + 4 + coded as usize, 0);
    let whole = u32::try_from(file.len() - 8)?;
    file.splice(4..8, whole.to_le_bytes());
    assert!(room(ImageFormat::WebP, (4, 4), &file) > MAX_ROOM);
    assert!(unpack(&file).is_none());
    Ok(())
}

/// Not even what kind of file it is.
#[test]
fn nothing_of_a_file_is_read_before_its_turn() -> Outcome {
    let turn = UNPACKING.lock().unwrap_or_else(PoisonError::into_inner);
    let (tell, told) = mpsc::channel();
    let other = std::thread::spawn(move || tell.send(unpack(b"no picture").is_none()));
    let early = told.recv_timeout(Duration::from_millis(300));
    assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
    drop(turn);
    assert!(told.recv_timeout(Duration::from_secs(60))?);
    other.join().map_err(|_| "the thread failed")??;
    Ok(())
}
