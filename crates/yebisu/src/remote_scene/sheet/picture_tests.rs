use super::*;
use image::{DynamicImage, RgbImage};
use std::{error::Error, io::Cursor, path::PathBuf, process::Command, sync::mpsc, time::Duration};

type Outcome = Result<(), Box<dyn Error>>;

fn packed(width: u32, height: u32, format: ImageFormat) -> Result<Vec<u8>, Box<dyn Error>> {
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

/// Bits of a deflate stream, the lowest of a byte first.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn push(&mut self, code: &str) {
        for bit in code.bytes() {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if let (b'1', Some(last)) = (bit, self.bytes.last_mut()) {
                *last |= 1 << (self.used % 8);
            }
            self.used += 1;
        }
    }
}

/// So many zeros and one more, packed 150 to one.
fn zeros(groups: u32) -> Vec<u8> {
    // The only block, with the fixed codes, and a zero.
    let mut bits = Bits::default();
    bits.push("11000110000");
    for _ in 0..groups {
        // 258 times what was there last.
        bits.push("1100010100000");
    }
    bits.push("0000000");
    let sum = ((groups * 258 + 1) % 65_521) << 16 | 1;
    [&[0x78, 0x01], &bits.bytes[..], &sum.to_be_bytes()].concat()
}

/// One part of a PNG.
fn part(name: &[u8; 4], data: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let whole = [name, data].concat();
    let sum = whole.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
        })
    });
    let size = u32::try_from(data.len())?.to_be_bytes();
    Ok([&size[..], &whole, &(!sum).to_be_bytes()].concat())
}

/// A small PNG with a colour profile of this many MiB.
fn with_profile(mib: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut file = packed(64, 64, ImageFormat::Png)?;
    let profile = [b"p\0\0", &zeros((mib << 20) / 258)[..]].concat();
    // Behind the signature and the first part, which say the size.
    file.splice(33..33, part(b"iCCP", &profile)?);
    Ok(file)
}

/// The same PNG in a file for icons.
fn as_icon(png: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let size = u32::try_from(png.len())?.to_le_bytes();
    let head = [0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 24, 0];
    Ok([&head[..], &size, &22_u32.to_le_bytes(), png].concat())
}

/// A number of this process in MiB.
#[cfg(target_os = "linux")]
fn memory(name: &str) -> Result<usize, Box<dyn Error>> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find_map(|line| line.strip_prefix(name));
    let kib = line.and_then(|line| line.split_whitespace().nth(1));
    Ok(kib.ok_or("no number")?.parse::<usize>()? / 1024)
}

/// What a file takes, measured where nothing else runs.
#[cfg(target_os = "linux")]
#[test]
fn no_part_of_a_file_takes_more_room_than_there_is() -> Outcome {
    const FILE: &str = "YEBISU_PICTURE_TEST_FILE";
    if let Some(path) = std::env::var_os(FILE) {
        let bytes = std::fs::read(path)?;
        let before = memory("VmRSS")?;
        let size = unpack(&bytes).map(|picture| picture.dimensions());
        let more = memory("VmHWM")?.saturating_sub(before);
        println!("{} bytes, {size:?}, {more} MiB", bytes.len());
        assert!(more < 100, "{more} MiB");
        return Ok(());
    }
    let png = with_profile(400)?;
    let place: PathBuf = std::env::temp_dir();
    let mut failed = Vec::new();
    for (name, bytes) in [("png", &png), ("ico", &as_icon(&png)?)] {
        let path = place.join(format!("yebisu-picture-{}.{name}", std::process::id()));
        std::fs::write(&path, bytes)?;
        let done = Command::new(std::env::current_exe()?)
            .args(["--exact", "--nocapture"])
            .arg(concat!(
                "remote_scene::sheet::picture::tests::",
                "no_part_of_a_file_takes_more_room_than_there_is"
            ))
            .env(FILE, &path)
            .output();
        std::fs::remove_file(&path)?;
        let done = done?;
        let words = String::from_utf8_lossy(&done.stdout);
        let words = words.lines().find(|line| line.contains(" MiB"));
        println!("{name}: {words:?}");
        if words.is_none() || !done.status.success() {
            failed.push(name);
        }
    }
    assert_eq!(failed, [""; 0]);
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
