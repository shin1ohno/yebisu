use super::*;

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len()).unwrap_or(0);
    let mut chunk = [name.as_slice(), &length.to_le_bytes(), body].concat();
    if body.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

fn file(kind: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    let mut format = Vec::new();
    format.extend(kind.to_le_bytes());
    format.extend(channels.to_le_bytes());
    format.extend(rate.to_le_bytes());
    format.extend([0; 6]);
    format.extend(bits.to_le_bytes());
    let chunks = [
        chunk(b"fmt ", &format),
        chunk(b"LIST", b"odd"),
        chunk(b"data", data),
    ];
    [b"RIFF\0\0\0\0WAVE".as_slice(), &chunks.concat()].concat()
}

fn samples(file: &[u8]) -> Option<Vec<f32>> {
    read(file).map(|wave| wave.samples)
}

#[test]
fn samples_of_every_width_are_read() {
    let half = [
        (1, 8, vec![192]),
        (1, 16, vec![0, 0x40]),
        (1, 24, vec![0, 0, 0x40]),
        (1, 32, vec![0, 0, 0, 0x40]),
        (3, 32, 0.5_f32.to_le_bytes().to_vec()),
    ];
    for (kind, bits, data) in half {
        let read = samples(&file(kind, 1, 44_100, bits, &data));
        assert_eq!(read, Some(vec![0.5]), "{kind} {bits}");
    }
    let wave = read(&file(1, 2, 8_000, 16, &[0; 9]));
    let stereo = Wave {
        channels: 2,
        rate: 8_000,
        samples: vec![0.0; 4],
    };
    assert_eq!(wave, Some(stereo), "half a frame is left out");
}

#[test]
fn a_sound_is_short_and_no_louder_than_a_file_can_be() {
    let long = vec![128; 4_000 * (MAX_SECONDS + 5)];
    let read = samples(&file(1, 1, 4_000, 8, &long));
    assert_eq!(read.map(|samples| samples.len()), Some(4_000 * MAX_SECONDS));
    for (value, heard) in [(f32::NAN, 0.0), (f32::INFINITY, 0.0), (900.0, 1.0)] {
        let read = samples(&file(3, 1, 44_100, 32, &value.to_le_bytes()));
        assert_eq!(read, Some(vec![heard]));
    }
}

#[test]
fn what_is_no_such_file_is_none() {
    let good = file(1, 1, 44_100, 16, &[1, 2, 3, 4]);
    // Cut anywhere before its samples.
    for end in 0..good.len() - 4 {
        assert_eq!(samples(good.get(..end).unwrap_or_default()), None, "{end}");
    }
    for (kind, channels, rate, bits) in [
        (2, 1, 44_100, 16),
        (1, 0, 44_100, 16),
        (1, 9, 44_100, 16),
        (1, 1, 0, 16),
        (1, 1, u32::MAX, 16),
        (1, 1, 44_100, 0),
        (3, 1, 44_100, 16),
    ] {
        let file = file(kind, channels, rate, bits, &[0; 4]);
        assert_eq!(samples(&file), None, "{kind} {channels} {rate} {bits}");
    }
    let mut endless = good;
    if let Some(length) = endless.get_mut(16..20) {
        length.fill(0xff);
    }
    assert_eq!(samples(&endless), None);
}
