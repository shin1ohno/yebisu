use super::*;
use zstd::{bulk::Compressor, zstd_safe::CParameter};

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

pub fn pack(data: &[u8], level: i32) -> Vec<u8> {
    let mut compressor = ok(Compressor::new(level));
    ok(compressor.set_parameter(CParameter::WindowLog(23)));
    ok(compressor.compress(data))
}

/// Repeatable noise.
pub fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    };
    (0..len).map(|_| next()).collect()
}

/// Screens drawn again and again with small changes.
fn redraws(frames: usize) -> Vec<u8> {
    let words = noise(4_000, 9);
    let mut out = Vec::new();
    for frame in 0..frames {
        out.extend_from_slice(b"\x1b[2J\x1b[H");
        for row in 0..30 {
            let from = (row * 97 + frame / 10) % 3_000;
            let line = words[from..from + 60].iter().map(|byte| b' ' + byte % 90);
            out.extend(line);
            out.extend_from_slice(format!("\x1b[3{}m{frame}\r\n", row % 8).as_bytes());
        }
    }
    out
}

#[test]
fn every_kind_of_block_unpacks_to_what_was_packed() {
    let mut mixed = noise(200_000, 3);
    mixed.extend(vec![b'x'; 300_000]);
    mixed.extend(redraws(40));
    let samples = [
        Vec::new(),
        b"a".to_vec(),
        vec![0; 1],
        "日本語の行\r\n".repeat(7).into_bytes(),
        vec![b'z'; 1_000_000],
        noise(300, 5),
        noise(140_000, 6),
        redraws(3),
        redraws(120),
        mixed,
    ];
    for level in [-5, 1, 3, 6, 9, 13, 17, 19] {
        for data in &samples {
            let frame = pack(data, level);
            assert!(ok(inflate(&frame, data.len())) == *data, "level {level}");
        }
    }
}

#[test]
fn a_frame_unpacks_only_to_the_size_it_declares() {
    let data = redraws(4);
    let frame = pack(&data, 6);
    assert!(matches!(
        inflate(&frame, data.len() - 1),
        Err(Error::TooLarge { got, .. }) if got == data.len() as u64
    ));
    // Magic, descriptor, then the size: a single segment has no window byte.
    let size = data.len() as u16 - 256;
    let at = 5;
    assert_eq!(
        &frame[at..at + 2],
        &size.to_le_bytes(),
        "the frame's layout"
    );
    for wrong in [size - 1, size + 1, 0, u16::MAX] {
        let mut frame = frame.clone();
        frame[at..at + 2].copy_from_slice(&wrong.to_le_bytes());
        assert!(inflate(&frame, 1 << 20).is_err(), "{wrong}");
    }
}

#[test]
fn one_whole_frame_and_nothing_else() {
    let data = redraws(3);
    let frame = pack(&data, 6);
    for cut in 0..frame.len() {
        assert!(inflate(&frame[..cut], 1 << 20).is_err(), "{cut}");
    }
    let mut longer = frame.clone();
    longer.push(0);
    assert!(inflate(&longer, 1 << 20).is_err());
    assert!(inflate(&[&frame[..], &frame].concat(), 1 << 20).is_err());
    let skippable = [&[0x50, 0x2a, 0x4d, 0x18, 1, 0, 0, 0, 7][..], &frame].concat();
    assert!(inflate(&skippable, 1 << 20).is_err());
}

/// 128 KiB from four bytes: a small file could fill any memory.
#[test]
fn blocks_beyond_the_declared_size_are_refused_before_they_are_unpacked() {
    const RUN: usize = 128 << 10;
    // The first block fits. The second is one byte more than what is left; its
    // refusal names it, so no later one was looked at.
    let declared = 2 * RUN - 1;
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0b1010_0000];
    frame.extend_from_slice(&(declared as u32).to_le_bytes());
    for left in (0..5_000).rev() {
        let header = RUN << 3 | 1 << 1 | usize::from(left == 0);
        frame.extend_from_slice(&header.to_le_bytes()[..3]);
        frame.push(b'x');
    }
    assert!(matches!(
        inflate(&frame, 1 << 20),
        Err(Error::TooLarge { what: WHAT, got, limit })
            if got == 2 * RUN as u64 && limit == declared as u64
    ));
}

#[test]
fn a_block_that_asks_for_gigabytes_is_refused_before_it_is_unpacked() {
    // 60,000 sequences that each repeat the last 4 bytes 131,074 times.
    let count = 60_000_u16;
    let mut content = vec![1 << 3, b'x', 255];
    content.extend_from_slice(&(count - 0x7f00).to_le_bytes());
    // One symbol for all: no literals, the last offset, the longest match.
    content.extend_from_slice(&[0b01_01_01_00, 0, 0, 52]);
    content.extend(vec![0xff; usize::from(count) * 2]);
    content.push(1);
    let header = |len: usize, kind: usize, last: usize| (len << 3 | kind << 1 | last).to_le_bytes();
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0b1010_0000];
    frame.extend_from_slice(&(1_u32 << 20).to_le_bytes());
    frame.extend_from_slice(&header(16, 0, 0)[..3]);
    frame.extend_from_slice(&[b'a'; 16]);
    frame.extend_from_slice(&header(content.len(), 2, 1)[..3]);
    frame.extend_from_slice(&content);
    assert!(matches!(
        inflate(&frame, 1 << 20),
        Err(Error::TooLarge {
            what: "zstd block",
            ..
        })
    ));
}

#[test]
fn damage_is_an_error_or_other_bytes_but_never_a_panic() {
    let data = redraws(2);
    for level in [1, 6, 19] {
        let frame = pack(&data, level);
        for at in 0..frame.len() {
            for bit in 0..8 {
                let mut damaged = frame.clone();
                damaged[at] ^= 1 << bit;
                if let Ok(out) = inflate(&damaged, 1 << 20) {
                    assert!(out.len() <= 1 << 20);
                }
            }
        }
    }
}
