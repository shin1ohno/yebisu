//! What unpacking takes, measured: every file in a process of its own, where nothing
//! else runs. Only Linux tells it in this way.
use super::{BESIDE, KINDS, PictureFile, forms::*};
use crate::{
    handoff::{CORE_IMAGE_LIMIT, Payload, prepare},
    remote_scene::sheet::picture::unpack,
    terminal_painter::decode,
};
use sheprd_client::protocol::{
    SurfaceGraphicsAssetKey, SurfaceGraphicsFormat, SurfaceGraphicsSource, SurfaceGraphicsTarget,
};
use std::{
    error::Error,
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const MIB: u64 = 1024 * 1024;
/// Less than the limits of yebisu, which would make large files of all forms. A PNG has
/// more, because most of it is for what stands beside its picture.
const ROOM: u64 = 32 * MIB;
/// For the file, its copies and what the process loads to read one.
const ON_TOP: u64 = 12;

/// A way on which files come, and whether it shows one.
type Way = (&'static str, fn(Vec<u8>) -> bool);

const WAYS: [Way; 5] = [
    ("the room", |bytes| {
        let room = ROOM + beside(&bytes);
        let file = PictureFile::open(&bytes, KINDS, 65_535, room);
        file.and_then(PictureFile::picture).is_ok()
    }),
    ("sheet and gallery", |bytes| unpack(&bytes).is_some()),
    ("terminal", |bytes| decode(&placed(&bytes), &bytes).is_ok()),
    ("paste", |bytes| {
        prepare(Payload::Image(bytes), CORE_IMAGE_LIMIT).is_ok()
    }),
    // Made smaller until next to nothing of it is left.
    ("paste, small", |bytes| {
        prepare(Payload::Image(bytes), 1_000).is_ok()
    }),
];
fn beside(file: &[u8]) -> u64 {
    if file.starts_with(b"\x89PNG") {
        BESIDE
    } else {
        0
    }
}

/// The PNG as Herdr sends it. What it says of its size need not be true.
fn placed(png: &[u8]) -> SurfaceGraphicsAssetKey {
    SurfaceGraphicsAssetKey {
        source: SurfaceGraphicsSource::Terminal {
            target: SurfaceGraphicsTarget::Pane {
                pane_id: "p1".into(),
            },
            image_id: 1,
        },
        image_width: 1,
        image_height: 1,
        format: SurfaceGraphicsFormat::Png,
        data_len: png.len() as u64,
        data_fingerprint: 0,
    }
}
const WAY: &str = "YEBISU_PICTURE_TEST_WAY";
const FILE: &str = "YEBISU_PICTURE_TEST_FILE";

/// A number of this process in KiB.
fn memory(name: &str) -> Outcome<u64> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find_map(|line| line.strip_prefix(name));
    let kib = line.and_then(|line| line.split_whitespace().nth(1));
    Ok(kib.ok_or("no number")?.parse()?)
}

/// What another process runs for one file. Alone it has nothing to do.
#[test]
fn one_file() -> Outcome {
    let (Ok(way), Some(path)) = (std::env::var(WAY), std::env::var_os(FILE)) else {
        return Ok(());
    };
    let (_, open) = WAYS.iter().find(|(name, _)| *name == way).ok_or("no way")?;
    let bytes = std::fs::read(path)?;
    let before = memory("VmRSS")?;
    let is_shown = open(bytes);
    let more = memory("VmHWM")?.saturating_sub(before);
    println!("\nmeasured {is_shown} {}", more / 1024);
    Ok(())
}

/// Whether a picture came of it, and how many MiB it took.
fn measured(way: &str, bytes: &[u8]) -> Outcome<(bool, u64)> {
    static FILES: AtomicU32 = AtomicU32::new(0);
    let count = FILES.fetch_add(1, Ordering::Relaxed);
    let name = format!("yebisu-picture-{}-{count}", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, bytes)?;
    let done = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "--nocapture",
            "picture_file::room_tests::one_file",
        ])
        .env(WAY, way)
        .env(FILE, &path)
        // Else glibc keeps what was given back, to give it out again.
        .env("MALLOC_MMAP_THRESHOLD_", "65536")
        .output();
    std::fs::remove_file(&path)?;
    let done = done?;
    let words = String::from_utf8_lossy(&done.stdout);
    let line = words
        .lines()
        .find_map(|line| line.strip_prefix("measured "));
    let (is_shown, more) = line
        .and_then(|line| line.split_once(' '))
        .ok_or("it ended")?;
    Ok((is_shown.parse()?, more.parse()?))
}

/// A form, the bytes that are reckoned for each of its dots, and a file of this size.
type Form = (&'static str, u64, Box<dyn Fn((u32, u32)) -> Vec<u8>>);

fn jpegs() -> Vec<Form> {
    const ONE: &[(u32, u32)] = &[(1, 1)];
    const THREE: &[(u32, u32)] = &[(1, 1); 3];
    const HALF: &[(u32, u32)] = &[(2, 2), (1, 1), (1, 1)];
    const FOUR: &[(u32, u32)] = &[(1, 1); 4];
    type Kind = (
        &'static str,
        u64,
        u8,
        &'static [(u32, u32)],
        &'static [&'static [usize]],
    );
    const FORMS: [Kind; 12] = [
        ("jpeg", 3, 0xc0, THREE, &[&[0, 1, 2]]),
        ("jpeg of halves", 3, 0xc0, HALF, &[&[0, 1, 2]]),
        ("jpeg of four", 3, 0xc1, FOUR, &[&[0, 1, 2, 3]]),
        ("jpeg of grey", 1, 0xc0, ONE, &[&[0]]),
        ("jpeg in scans", 9, 0xc0, THREE, &[&[0], &[1], &[2]]),
        ("jpeg in two scans", 9, 0xc1, THREE, &[&[0, 1], &[2]]),
        (
            "jpeg of halves in scans",
            6,
            0xc0,
            HALF,
            &[&[0], &[1], &[2]],
        ),
        (
            "jpeg of four in scans",
            11,
            0xc0,
            FOUR,
            &[&[0], &[1], &[2], &[3]],
        ),
        ("jpeg in passes", 9, 0xc2, THREE, &[&[0, 1, 2]]),
        ("jpeg of halves in passes", 6, 0xc2, HALF, &[&[0, 1, 2]]),
        ("jpeg of four in passes", 11, 0xc2, FOUR, &[&[0, 1, 2, 3]]),
        ("jpeg of grey in passes", 3, 0xc2, ONE, &[&[0]]),
    ];
    let forms = FORMS
        .into_iter()
        .map(|(name, per_dot, frame, colours, scans)| {
            let jpeg = Jpeg {
                frame,
                colours,
                scans,
            };
            let file: Box<dyn Fn((u32, u32)) -> Vec<u8>> = Box::new(move |size| jpeg.file(size));
            (name, per_dot, file)
        });
    let scans = Jpeg {
        frame: 0xc0,
        colours: THREE,
        scans: &[&[0], &[1], &[2]],
    };
    // The reader takes one byte more than such a part has. So it does not see the scan
    // of all colours behind it, but the next one.
    let hidden = move |size| {
        let short = segment(0xe0, &[1, 2, 3, 4]);
        let scan = segment(0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
        scans.behind([scans.head(size), short, scan].concat(), size)
    };
    let hidden: Form = ("jpeg with a hidden scan", 11, Box::new(hidden));
    forms.chain([hidden]).collect()
}

fn others() -> Vec<Form> {
    const CHANGES: Lossless = Lossless {
        changes: true,
        tables: 0,
    };
    let png = |name, per_dot, colours, bits, passes| -> Form {
        let png = Png {
            colours,
            bits,
            passes,
        };
        (name, per_dot, Box::new(move |size| png.file(size, &[])))
    };
    vec![
        png("png of 16 bits", 8, 6, 16, false),
        png("png of 16 bits in passes", 8, 6, 16, true),
        png("png of grey and 16 bits", 4, 4, 16, false),
        png("png with a table", 3, 3, 8, false),
        png("png with a table in passes", 3, 3, 2, true),
        png("png of one bit", 1, 0, 1, false),
        ("gif", 5, Box::new(|size| gif(size, size, false))),
        ("gif in passes", 5, Box::new(|size| gif(size, size, true))),
        (
            "gif larger than its screen",
            5,
            Box::new(|size| gif((1, 1), size, false)),
        ),
        (
            "gif of a part of its screen",
            10,
            Box::new(|(width, height)| gif((width, height), (width - 1, height), false)),
        ),
        (
            "webp without loss",
            12,
            Box::new(|size| webp(&[(b"VP8L", &CHANGES.picture(size))])),
        ),
        (
            "webp with loss",
            12,
            Box::new(|size| webp(&[(b"VP8 ", &lossy(size))])),
        ),
        (
            "webp with loss, seen through",
            12,
            Box::new(|size| {
                let first = extended(size, false, true);
                webp(&[
                    (b"VP8X", &first),
                    (b"ALPH", &CHANGES.alpha()),
                    (b"VP8 ", &lossy(size)),
                ])
            }),
        ),
        (
            "webp that moves",
            12,
            Box::new(|size| moving(size, &[(b"VP8L", &CHANGES.picture(size))])),
        ),
        (
            "webp with loss that moves",
            12,
            Box::new(|size| {
                moving(
                    size,
                    &[(b"ALPH", &CHANGES.alpha()), (b"VP8 ", &lossy(size))],
                )
            }),
        ),
    ]
}

/// Each form in the largest size that fits, and in one that is a little larger.
#[test]
fn no_form_of_a_file_takes_more_than_its_room() -> Outcome {
    let mut wrong = Vec::new();
    for (name, per_dot, file) in jpegs().into_iter().chain(others()) {
        let side = |room: u64| (room as f64 / per_dot as f64).sqrt() as u32;
        let most = side(ROOM);
        let inner = side(ROOM - 768 * u64::from(most) - MIB);
        let (is_shown, more) = measured("the room", &file((inner, inner)))?;
        println!("{name}: {inner} each way, {is_shown}, {more} MiB");
        if !is_shown || more > ROOM / MIB + ON_TOP {
            wrong.push((name, inner, is_shown, more));
        }
        let (is_shown, more) = measured("the room", &file((most + 64, most + 64)))?;
        if is_shown || more > ON_TOP {
            wrong.push((name, most + 64, is_shown, more));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

/// A small picture, and much that stands in its file beside it.
#[test]
fn nothing_else_in_a_file_takes_more_than_its_room() -> Outcome {
    const SIZE: (u32, u32) = (64, 64);
    let png = |parts: Vec<u8>| {
        Png {
            colours: 2,
            bits: 8,
            passes: false,
        }
        .file(SIZE, &parts)
    };
    let jpeg = |parts: Vec<u8>| {
        let scans: &[&[usize]] = &[&[0, 1, 2]];
        let jpeg = Jpeg {
            frame: 0xc0,
            colours: &[(1, 1); 3],
            scans,
        };
        let mut file = jpeg.file(SIZE);
        file.splice(2..2, parts);
        file
    };
    let profile = |mib: u64| png(part(b"iCCP", &[b"p\0\0", &zeros(mib * MIB)[..]].concat()));
    // The same PNG in a file for icons.
    let icon = |png: Vec<u8>| {
        let head = [0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 24, 0];
        let size = (png.len() as u32).to_le_bytes();
        [&head[..], &size, &22_u32.to_le_bytes(), &png].concat()
    };
    let tables = |tables| {
        let picture = Lossless {
            changes: true,
            tables,
        }
        .picture((4, 4));
        webp(&[(b"VP8L", &picture)])
    };
    let itext = part(b"iTXt", b"k\0\0\0a\0b\0c");
    let text = part(b"tEXt", b"k\0a");
    let long = part(b"tEXt", &[&b"k\0"[..], &[0xe4; 1_000]].concat());
    let camera = |size: usize| part(b"eXIf", &vec![1; size]);
    let piece = segment(0xe2, b"ICC_PROFILE\0\x01\x01a");
    let files = [
        (
            "small texts",
            png(itext.repeat(55_000)),
            png(itext.repeat(600_000)),
        ),
        (
            "smaller texts",
            png(text.repeat(55_000)),
            png(text.repeat(800_000)),
        ),
        (
            "long texts",
            png(long.repeat(12_000)),
            png(long.repeat(20_000)),
        ),
        (
            "a camera's words",
            png(camera(15_000_000)),
            png(camera(20_000_000)),
        ),
        ("a profile", profile(20), profile(400)),
        (
            "pieces of a profile",
            jpeg(piece.repeat(60_000)),
            jpeg(piece.repeat(600_000)),
        ),
        ("tables", tables(400), tables(2_500)),
        ("an icon", png(Vec::new()), icon(profile(400))),
    ];
    let mut wrong = Vec::new();
    for (name, small, large) in files {
        for (bytes, is_meant) in [(small, true), (large, false)] {
            let (is_shown, more) = measured("the room", &bytes)?;
            println!("{name}: {} bytes, {is_shown}, {more} MiB", bytes.len());
            let most = ROOM + beside(&bytes) + 3 * bytes.len() as u64;
            // A profile that is too large is left out, and the picture is shown.
            let is_left_out = name == "a profile";
            if is_shown != (is_meant || is_left_out) || more > most / MIB + ON_TOP {
                wrong.push((name, bytes.len(), is_shown, more));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

/// The same with the limits of each way, and with what it makes of the picture.
#[test]
fn every_way_has_its_limit() -> Outcome {
    let scans: &[&[usize]] = &[&[0], &[1], &[2]];
    let scans = Jpeg {
        frame: 0xc0,
        colours: &[(1, 1); 3],
        scans,
    };
    let photo = Jpeg {
        frame: 0xc0,
        colours: &[(2, 2), (1, 1), (1, 1)],
        scans: &[&[0, 1, 2]],
    };
    let png = |colours, bits| Png {
        colours,
        bits,
        passes: false,
    };
    let camera = (4_032, 3_024);
    let texts = part(b"iTXt", b"k\0\0\0a\0b\0c").repeat(550_000);
    let files = [
        // As a camera makes them, of 12 and 48 megapixels.
        ("sheet and gallery", photo.file(camera), true, 50),
        ("sheet and gallery", photo.file((8_064, 6_048)), true, 160),
        ("sheet and gallery", scans.file((8_192, 8_192)), false, 200),
        (
            "sheet and gallery",
            gif((6_900, 6_900), (6_900, 6_900), false),
            false,
            200,
        ),
        (
            "sheet and gallery",
            png(2, 8).file((7_000, 7_000), &texts),
            false,
            200,
        ),
        ("paste", photo.file(camera), true, 100),
        ("paste", scans.file((8_192, 8_192)), false, 552),
        // A row is as large as the picture, which is not too large.
        ("paste", png(0, 8).file((48 << 20, 1), &[]), false, 100),
        // What is made of it takes less than the picture itself.
        ("paste, small", photo.file(camera), true, 70),
        (
            "paste, small",
            png(6, 16).file((2_000, 2_000), &[]),
            true,
            60,
        ),
        // The texture takes up to 64 MiB, and nothing more grows with the picture.
        ("terminal", png(0, 1).file((10_000, 2_000), &[]), true, 100),
        ("terminal", png(0, 8).file((48, 48), &texts), false, 170),
    ];
    let mut wrong = Vec::new();
    for (way, bytes, is_meant, most) in files {
        let (is_shown, more) = measured(way, &bytes)?;
        println!(
            "{way}: {} bytes, {is_shown}, {more} MiB of {most}",
            bytes.len()
        );
        if is_shown != is_meant || more > most + ON_TOP {
            wrong.push((way, bytes.len(), is_shown, more));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}
