//! What unpacking takes, measured. Only Linux tells it in this way.
use super::{tests::packed, unpack};
use image::ImageFormat;
use std::{error::Error, process::Command};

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
fn memory(name: &str) -> Result<usize, Box<dyn Error>> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find_map(|line| line.strip_prefix(name));
    let kib = line.and_then(|line| line.split_whitespace().nth(1));
    Ok(kib.ok_or("no number")?.parse::<usize>()? / 1024)
}

/// What a file takes, measured where nothing else runs.
#[test]
fn no_part_of_a_file_takes_more_room_than_there_is() -> Result<(), Box<dyn Error>> {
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
    let place = std::env::temp_dir();
    let mut failed = Vec::new();
    for (name, bytes) in [("png", &png), ("ico", &as_icon(&png)?)] {
        let path = place.join(format!("yebisu-picture-{}.{name}", std::process::id()));
        std::fs::write(&path, bytes)?;
        let done = Command::new(std::env::current_exe()?)
            .args(["--exact", "--nocapture"])
            .arg(concat!(
                "remote_scene::sheet::picture::room_tests::",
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
