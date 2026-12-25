use super::*;
use miniz_oxide::deflate::compress_to_vec_zlib;

fn job(format: Format, zlib: bool, (width, height): (u32, u32), data: Vec<u8>) -> Job {
    Job {
        id: 1,
        format,
        zlib,
        width,
        height,
        data,
        _held: Held::default(),
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut data = Vec::new();
    RgbaImage::from_pixel(width, height, image::Rgba([1, 2, 3, 255]))
        .write_to(&mut Cursor::new(&mut data), image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("png: {e}"));
    data
}

fn pixels(job: &Job) -> Vec<u8> {
    let picture = decode(job).unwrap_or_else(|e| panic!("decode: {e}"));
    assert_eq!(picture.image.size(), (job.width, job.height));
    picture.image.pixels().to_vec()
}

#[test]
fn f39_every_format_becomes_the_same_texture() {
    // The atlas takes blue first.
    let texture = [3, 2, 1, 255].repeat(6);
    for (format, data) in [
        (Format::Rgb, [1, 2, 3].repeat(6)),
        (Format::Rgba, [1, 2, 3, 255].repeat(6)),
        (Format::Png, png(3, 2)),
    ] {
        let packed = compress_to_vec_zlib(&data, 6);
        if format == Format::Png {
            assert_eq!(png_size(&data, false), Ok((3, 2)));
            assert_eq!(png_size(&packed, true), Ok((3, 2)));
        }
        assert_eq!(pixels(&job(format, false, (3, 2), data)), texture);
        assert_eq!(pixels(&job(format, true, (3, 2), packed)), texture);
    }
}

#[test]
fn f39_damaged_and_lying_images_are_refused() {
    let refused = |job: Job| decode(&job).err();
    let bomb = compress_to_vec_zlib(&vec![0; 1 << 22], 6);
    assert_eq!(
        refused(job(Format::Rgba, true, (2, 2), bomb.clone())),
        Some(Refusal::Big)
    );
    assert_eq!(
        refused(job(Format::Rgba, true, (2, 2), bomb[..40].to_vec())),
        Some(Refusal::Big)
    );
    assert_eq!(
        refused(job(Format::Rgba, true, (2, 2), b"not zlib".to_vec())),
        Some(Refusal::Compression)
    );
    assert_eq!(
        refused(job(Format::Rgba, false, (2, 2), vec![0; 15])),
        Some(Refusal::Short)
    );
    let mut cut = png(3, 2);
    cut.truncate(50);
    assert_eq!(png_size(&cut, false), Ok((3, 2)));
    assert_eq!(
        refused(job(Format::Png, false, (3, 2), cut)),
        Some(Refusal::BadPng)
    );
    // Another size than its header had is another image.
    assert!(refused(job(Format::Png, false, (2, 2), png(3, 2))).is_some());
    assert_eq!(png_size(b"GIF89a", false), Err(Refusal::BadPng));
    let mut huge = png(3, 2);
    huge[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
    assert_eq!(png_size(&huge, false), Err(Refusal::Big));
}

#[test]
fn f39_a_terminal_has_one_image_read_at_a_time() {
    let mut queue = Queue::default();
    for id in 1..=3 {
        queue.push(Job {
            id,
            ..job(Format::Rgba, false, (1, 1), vec![0; 4])
        });
    }
    // While one is out, the others stay.
    queue.sent = Some(99);
    assert!(queue.poll().is_empty());
    assert_eq!(queue.waiting(), 3);
    queue.sent = None;
    let mut done = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    assert!(queue.poll().is_empty());
    assert!(!queue.withdraw(1), "the first is being read");
    assert!(queue.withdraw(2));
    while !queue.idle() {
        assert!(Instant::now() < deadline);
        done.extend(queue.poll().into_iter().map(|(id, _)| id));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(done, [1, 3]);
}

/// The colour profile of a PNG is compressed as well, and inflates before a
/// pixel is read: a file of 32 MiB could ask for 32 GiB.
#[test]
fn f39_a_png_can_not_grow_beside_its_pixels() {
    let with_profile = |length: usize| {
        let data = png(3, 2);
        let mut chunk = b"iCCPp\0\0".to_vec();
        chunk.resize(4 + length, 0x55);
        let mut crc = u32::MAX;
        for byte in &chunk {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = crc >> 1 ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 };
            }
        }
        // Behind the signature and the header chunk.
        let mut output = data[..33].to_vec();
        output.extend_from_slice(&u32::try_from(length).unwrap_or(0).to_be_bytes());
        output.extend_from_slice(&chunk);
        output.extend_from_slice(&(!crc).to_be_bytes());
        output.extend_from_slice(&data[33..]);
        decode(&job(Format::Png, false, (3, 2), output)).map(|picture| picture.image.size())
    };
    assert_eq!(with_profile(1000), Ok((3, 2)));
    assert_eq!(with_profile(17 * 1024 * 1024), Err(Refusal::BadPng));
}
