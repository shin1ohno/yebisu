use super::*;

fn read(source: &impl Source, offset: u64, len: usize) -> Result<Vec<u8>> {
    let mut out = vec![0; len];
    source.read_at(offset, &mut out).map(|()| out)
}

#[test]
fn bytes_in_memory_are_a_source() {
    let shared: Arc<[u8]> = Arc::from(&b"abcdef"[..]);
    assert_eq!(read(&shared, 2, 3).ok(), Some(b"cde".to_vec()));
    let boxed: Box<dyn Source> = Box::new(b"abcdef".to_vec());
    assert_eq!((boxed.len(), read(&boxed, 6, 0).ok()), (6, Some(vec![])));
    for (offset, len) in [(6, 1), (0, 7), (7, 0), (u64::MAX, 1), (u64::MAX, 0)] {
        assert!(read(&boxed, offset, len).is_err(), "{offset} {len}");
    }
    assert!(Vec::<u8>::new().is_empty() && Source::is_empty(&[][..]));
}

#[cfg(feature = "seal")]
mod sealed {
    use super::{Cache, Sealed, Source, read};
    use crate::sealed::{Key, Opened, seal};

    fn ok<T>(result: crate::Result<T>) -> T {
        result.unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_sealed_file_reads_like_its_content_and_keeps_few_blocks() {
        let content: Vec<u8> = (0..300_000_u32).map(|at| (at % 251) as u8).collect();
        let key = Key::from_bytes([3; 32]);
        let file = ok(seal(&key, "a", &content));
        let cache = Cache::new(130_000);
        let open = |start| {
            let file = ok(Opened::open(&key, "a", file.clone()));
            Sealed::new(file, start, cache.clone())
        };
        assert!(open(300_001).is_err());
        let source = ok(open(1_000));
        assert_eq!(source.len(), 299_000);
        for (offset, len) in [
            (0, 10),
            (64_000, 1_000),
            (0, 299_000),
            (298_999, 1),
            (5, 0),
            (100_000, 70_000),
        ] {
            let from = offset as usize + 1_000;
            assert!(ok(read(&source, offset, len)) == content[from..from + len]);
            assert!(cache.bytes() <= 130_000);
        }
        assert!(cache.bytes() > 60_000);
        assert!(read(&source, 298_999, 2).is_err());
        assert!(read(&source, u64::MAX, 2).is_err());
        cache.clear();
        assert_eq!(cache.bytes(), 0);
        // Two files never see each other's blocks.
        let other = ok(open(0));
        assert_eq!(ok(read(&source, 0, 4)), content[1_000..1_004]);
        assert_eq!(ok(read(&other, 0, 4)), content[..4]);
    }

    #[test]
    fn a_damaged_block_is_an_error_where_it_is_read() {
        let key = Key::from_bytes([3; 32]);
        let mut file = ok(seal(&key, "a", &vec![7; 200_000]));
        file[70_000] ^= 1;
        let file = ok(Opened::open(&key, "a", file));
        let source = ok(Sealed::new(file, 0, Cache::new(1 << 20)));
        assert!(read(&source, 0, 65_536).is_ok());
        assert!(read(&source, 65_536, 1).is_err());
    }
}
