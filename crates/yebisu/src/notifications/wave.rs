//! Reads a WAV file of a host: plain samples, and nothing that a codec would have
//! to unpack. The file is untrusted, so every length is looked at before it is used,
//! and no more is kept than is played.

/// Seconds of a sound.
pub(super) const MAX_SECONDS: usize = 15;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wave {
    pub(super) channels: u16,
    pub(super) rate: u32,
    pub(super) samples: Vec<f32>,
}

#[derive(Clone, Copy)]
struct Format {
    is_float: bool,
    channels: u16,
    rate: u32,
    bits: u16,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn format(chunk: &[u8]) -> Option<Format> {
    const EXTENSIBLE: u16 = 0xfffe;
    let kind = match u16_at(chunk, 0)? {
        // The kind stands at the start of a longer name then.
        EXTENSIBLE => u16_at(chunk, 24)?,
        kind => kind,
    };
    let format = Format {
        is_float: kind == 3,
        channels: u16_at(chunk, 2)?,
        rate: u32_at(chunk, 4)?,
        bits: u16_at(chunk, 14)?,
    };
    let is_known = matches!((kind, format.bits), (1, 8 | 16 | 24 | 32) | (3, 32));
    let is_sane = (1..=8).contains(&format.channels) && (4_000..=192_000).contains(&format.rate);
    (is_known && is_sane).then_some(format)
}

fn sample(bytes: &[u8], is_float: bool) -> f32 {
    let value = match *bytes {
        [a] => (f32::from(a) - 128.0) / 128.0,
        [a, b] => f32::from(i16::from_le_bytes([a, b])) / 32_768.0,
        [a, b, c] => (i32::from_le_bytes([0, a, b, c]) as f32) / 2_147_483_648.0,
        [a, b, c, d] if is_float => f32::from_le_bytes([a, b, c, d]),
        [a, b, c, d] => (i32::from_le_bytes([a, b, c, d]) as f32) / 2_147_483_648.0,
        _ => 0.0,
    };
    // Never louder than a file can be.
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// The beginning of the sound, if it is a WAV file that this reads.
pub(super) fn read(file: &[u8]) -> Option<Wave> {
    if file.get(..4)? != b"RIFF" || file.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut rest, mut known) = (file.get(12..)?, None);
    loop {
        let name = rest.get(..4)?;
        let length = usize::try_from(u32_at(rest, 4)?).ok()?;
        let body = rest.get(8..)?;
        // A file that was written as it was recorded may name too great a length.
        let chunk = body.get(..length).unwrap_or(body);
        match (name, known) {
            (b"fmt ", _) => known = Some(format(chunk)?),
            (b"data", Some(format)) => return Some(wave(chunk, format)),
            _ => {}
        }
        rest = body.get(length.checked_add(length % 2)?..)?;
    }
}

fn wave(data: &[u8], format: Format) -> Wave {
    let width = usize::from(format.bits / 8);
    let channels = usize::from(format.channels);
    let most = usize::try_from(format.rate).unwrap_or(0) * channels * MAX_SECONDS;
    let count = (data.len() / width).min(most);
    let samples = data
        .chunks_exact(width)
        .take(count - count % channels)
        .map(|bytes| sample(bytes, format.is_float))
        .collect();
    Wave {
        channels: format.channels,
        rate: format.rate,
        samples,
    }
}

#[cfg(test)]
#[path = "wave_tests.rs"]
mod tests;
