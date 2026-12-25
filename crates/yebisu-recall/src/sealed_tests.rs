use super::*;
use std::cell::RefCell;

pub fn ok<T, E: fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

/// Repeatable content in which no two places are alike.
pub fn content(len: usize) -> Vec<u8> {
    (0..len as u32)
        .map(|at| (at.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect()
}

fn read(key: &Key, label: &str, sealed: &[u8]) -> Result<Vec<u8>> {
    Opened::open(key, label, sealed)?.read_all()
}

#[test]
fn content_of_every_size_comes_back() {
    let key = ok(Key::generate());
    for len in [
        0,
        1,
        100,
        BLOCK - 1,
        BLOCK,
        BLOCK + 1,
        3 * BLOCK,
        3 * BLOCK + 7,
    ] {
        let plain = content(len);
        let sealed = ok(seal(&key, "a/0.seg", &plain));
        let blocks = len.div_ceil(BLOCK).max(1);
        assert_eq!(sealed.len(), HEADER + len + blocks * TAG);
        let opened = ok(Opened::open(&key, "a/0.seg", &sealed));
        assert_eq!((opened.len(), opened.is_empty()), (len as u64, len == 0));
        assert!(ok(opened.read_all()) == plain, "{len}");
        // The same in parts, of any size.
        let mut sealed = Vec::new();
        let (first, rest) = plain.split_at(len.min(7));
        let (second, third) = rest.split_at(rest.len() / 2);
        ok(seal_to(
            &key,
            "a",
            &[first, second, &[], third],
            &mut |bytes| {
                sealed.extend_from_slice(bytes);
                Ok(())
            },
        ));
        assert_eq!(sealed.len(), HEADER + len + blocks * TAG);
        assert!(ok(read(&key, "a", &sealed)) == plain, "{len} in parts");
    }
}

#[test]
fn every_flipped_bit_is_an_error() {
    let key = ok(Key::generate());
    for len in [0, 90] {
        let sealed = ok(seal(&key, "a", &content(len)));
        for bit in 0..sealed.len() * 8 {
            let mut damaged = sealed.clone();
            damaged[bit / 8] ^= 1 << (bit % 8);
            assert!(read(&key, "a", &damaged).is_err(), "bit {bit}");
        }
    }
}

#[test]
fn a_file_cut_off_or_extended_does_not_open() {
    let key = ok(Key::generate());
    let small = ok(seal(&key, "a", &content(90)));
    for len in 0..small.len() {
        assert!(Opened::open(&key, "a", &small[..len]).is_err(), "{len}");
    }
    let mut extended = small.clone();
    extended.push(0);
    assert!(Opened::open(&key, "a", &extended).is_err());

    let large = ok(seal(&key, "a", &content(3 * BLOCK)));
    let sealed = SEALED as usize;
    // At, before and after the end of each block, where a cut is hardest to see.
    for blocks in 0..=3 {
        for len in [-17_isize, -16, -1, 0, 1, 16, 17] {
            let cut = (HEADER + blocks * sealed).saturating_add_signed(len);
            if cut < large.len() {
                assert!(Opened::open(&key, "a", &large[..cut]).is_err(), "{cut}");
            }
        }
    }
}

#[test]
fn a_block_belongs_to_its_file_and_its_place() {
    let key = ok(Key::generate());
    let first = ok(seal(&key, "a", &content(3 * BLOCK)));
    let second = ok(seal(&key, "a", &content(3 * BLOCK)));
    let place = |number: usize| {
        let start = HEADER + number * SEALED as usize;
        start..start + SEALED as usize
    };
    for number in 0..3 {
        // The same content, key, label and number, but another file.
        let mut mixed = first.clone();
        mixed[place(number)].copy_from_slice(&second[place(number)]);
        assert!(read(&key, "a", &mixed).is_err(), "{number}");
    }
    let mut swapped = first.clone();
    swapped[place(0)].copy_from_slice(&first[place(1)]);
    swapped[place(1)].copy_from_slice(&first[place(0)]);
    assert!(read(&key, "a", &swapped).is_err());
    let mut without = first.clone();
    without.drain(place(1));
    assert!(read(&key, "a", &without).is_err());
    // Damage is found when its block is read, and does not hide the others.
    let mut damaged = first.clone();
    damaged[place(1).start] ^= 1;
    let opened = ok(Opened::open(&key, "a", &damaged));
    assert!(opened.read_at(BLOCK as u64, 1).is_err());
    assert_eq!(ok(opened.read_at(0, 9)), content(9));
}

#[test]
fn another_key_label_or_kind_does_not_open() {
    let key = ok(Key::generate());
    let sealed = ok(seal(&key, "t/1.seg", b"text"));
    for label in ["t/2.seg", "t/1.se", "t/1.segg", ""] {
        assert!(read(&key, label, &sealed).is_err(), "{label}");
    }
    assert!(read(&ok(Key::generate()), "t/1.seg", &sealed).is_err());
    assert!(key.unwrap_key(&sealed, "t/1.seg").is_err());
    let mut later = sealed.clone();
    later[4] = 2;
    assert!(matches!(
        read(&key, "t/1.seg", &later),
        Err(Error::Version { version: 2, .. })
    ));
}

#[test]
fn any_range_is_the_same_as_in_the_content() {
    let key = ok(Key::generate());
    let plain = content(5 * BLOCK + 1_234);
    let sealed = ok(seal(&key, "a", &plain));
    let opened = ok(Opened::open(&key, "a", &sealed));
    let mut state = 1_u64;
    let mut below = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % limit
    };
    for round in 0..300 {
        let from = below(plain.len() + 1);
        let most = plain.len() - from;
        // Mostly short, as a search reads, and sometimes over several blocks.
        let len = below(if round % 4 == 0 { most } else { most.min(300) } + 1);
        let read = ok(opened.read_at(from as u64, len));
        assert!(read == plain[from..from + len], "{from} {len}");
    }
    let end = plain.len() as u64;
    assert_eq!(ok(opened.read_at(end, 0)), Vec::<u8>::new());
    for (from, len) in [(end, 1), (end - 1, 2), (u64::MAX, 1), (0, usize::MAX)] {
        assert!(opened.read_at(from, len).is_err());
    }
}

/// Remembers what was read, and gives it in small pieces.
struct Watched<'a> {
    bytes: &'a [u8],
    reads: RefCell<Vec<u64>>,
}

impl ReadAt for Watched<'_> {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.reads.borrow_mut().push(offset);
        let len = buf.len().min(10_000);
        self.bytes.read_at(offset, &mut buf[..len])
    }

    fn len(&self) -> io::Result<u64> {
        ReadAt::len(self.bytes)
    }
}

#[test]
fn only_the_blocks_that_are_needed_are_read() {
    let key = ok(Key::generate());
    let plain = content(9 * BLOCK);
    let sealed = ok(seal(&key, "a", &plain));
    let opened = ok(Opened::open(
        &key,
        "a",
        Watched {
            bytes: &sealed,
            reads: RefCell::default(),
        },
    ));
    opened.source.reads.borrow_mut().clear();
    let from = 4 * BLOCK - 5;
    assert_eq!(ok(opened.read_at(from as u64, 10)), plain[from..from + 10]);
    let blocks = HEADER as u64 + 3 * SEALED..HEADER as u64 + 5 * SEALED;
    assert!(
        opened
            .source
            .reads
            .borrow()
            .iter()
            .all(|at| blocks.contains(at))
    );
}

/// A file on a system that interrupts every other read and gives a few bytes at
/// a time.
struct Interrupted<'a> {
    bytes: &'a [u8],
    calls: RefCell<u32>,
}

impl ReadAt for Interrupted<'_> {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        *self.calls.borrow_mut() += 1;
        if *self.calls.borrow() % 2 == 1 {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let len = buf.len().min(1_000);
        self.bytes.read_at(offset, &mut buf[..len])
    }

    fn len(&self) -> io::Result<u64> {
        ReadAt::len(self.bytes)
    }
}

#[test]
fn an_interrupted_read_is_tried_again() {
    let key = ok(Key::generate());
    let plain = content(BLOCK + 5_000);
    let sealed = ok(seal(&key, "a", &plain));
    let source = Interrupted {
        bytes: &sealed,
        calls: RefCell::default(),
    };
    assert!(ok(ok(Opened::open(&key, "a", source)).read_all()) == plain);
}

#[cfg(unix)]
#[test]
fn a_file_on_disk_reads_at_any_place() {
    let key = ok(Key::generate());
    let plain = content(2 * BLOCK + 50);
    let path = std::env::temp_dir().join(format!("yebisu-recall-sealed-{}", std::process::id()));
    ok(std::fs::write(&path, ok(seal(&key, "a", &plain))));
    let file = ok(std::fs::File::open(&path));
    ok(std::fs::remove_file(&path));
    let opened = ok(Opened::open(&key, "a", file));
    let from = BLOCK - 10;
    assert_eq!(ok(opened.read_at(from as u64, 20)), plain[from..from + 20]);
    assert!(ok(opened.read_all()) == plain);
}

#[test]
fn two_files_with_the_same_content_look_nothing_alike() {
    let key = Key::from_bytes([7; 32]);
    let first = ok(seal(&key, "a", &[0; 64]));
    let second = ok(seal(&key, "a", &[0; 64]));
    let same = first[HEADER..]
        .iter()
        .zip(&second[HEADER..])
        .filter(|(a, b)| a == b)
        .count();
    assert!(same < 10, "{same} of 80 bytes");
}

#[test]
fn a_wrapped_key_comes_back_under_its_label_only() {
    let outer = ok(Key::generate());
    let inner = ok(Key::generate());
    assert_ne!(outer.expose(), inner.expose());
    let wrapped = ok(outer.wrap(&inner, "terminal 1"));
    let back = ok(outer.unwrap_key(&wrapped, "terminal 1"));
    assert_eq!(back.expose(), inner.expose());
    assert!(outer.unwrap_key(&wrapped, "terminal 2").is_err());
    assert!(inner.unwrap_key(&wrapped, "terminal 1").is_err());
    for len in 0..wrapped.len() {
        assert!(outer.unwrap_key(&wrapped[..len], "terminal 1").is_err());
    }
    // A wrapped key is not a file, and a file is not a key.
    assert!(read(&outer, "terminal 1", &wrapped).is_err());
    let short = ok(seal_as(Kind::Key, &outer, "terminal 1", &[1; 31]));
    assert!(outer.unwrap_key(&short, "terminal 1").is_err());
}

#[test]
fn a_key_is_never_printed_and_can_move_between_threads() {
    fn moves<T: Send + Sync>(_: &T) {}
    let key = Key::from_bytes([0x5a; 32]);
    assert_eq!(format!("{key:?}"), "Key");
    moves(&key);
    let sealed = ok(seal(&key, "a", b""));
    moves(&ok(Opened::open(&key, "a", sealed)));
    moves(&ok(Appender::new(&key, "a")));
}
