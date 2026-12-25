use super::*;
use crate::index::tests::{Dice, build, ok, some, uid, world};

fn sample() -> Vec<u8> {
    build(&world(&mut Dice(21), 3, 200_000))
}

#[test]
fn a_directory_comes_back() {
    let file = sample();
    let read = ok(Directory::read(&file));
    assert!(read.units.len() > 20 && read.buckets.len() > 50 && !read.frequent.is_empty());
    let mut again = file[..read.end as usize].to_vec();
    ok(read.write(&mut again));
    assert!(again == file);
    assert!(read.units.is_sorted_by(|a, b| a.last >= b.last));
    for stream in 0..read.streams.len() {
        let units = read
            .units_of(stream)
            .iter()
            .map(|id| read.units[*id as usize]);
        let mut lines = 0;
        for (number, unit) in units.enumerate() {
            assert_eq!((unit.stream, unit.number), (stream as u32, number as u32));
            assert_eq!(unit.before, lines);
            lines += unit.lines;
        }
        assert!(lines > 0);
    }
    assert!(read.units_of(3).is_empty() && read.units_of(99).is_empty());
    let bytes = read.resident();
    assert!(bytes > read.units.len() * 48 && bytes < 100_000, "{bytes}");
}

#[test]
fn a_foot_that_is_not_ours_is_refused() {
    let file = sample();
    let refused = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut file = file.clone();
        change(&mut file);
        match Directory::read(&file) {
            Ok(_) => panic!("read"),
            Err(error) => error,
        }
    };
    let len = file.len();
    assert!(matches!(
        refused(&|file| file[len - 5] = 2),
        Error::Version { version: 2, .. }
    ));
    assert!(matches!(
        refused(&|file| file[len - 1] = b'x'),
        Error::Invalid(_)
    ));
    assert!(matches!(
        refused(&|file| file[len - 40] ^= 1),
        Error::Invalid(_)
    ));
    assert!(matches!(
        refused(&|file| file[len - 6] ^= 1),
        Error::Invalid(_)
    ));
    assert!(matches!(
        refused(&|file| file[len - 10] = 0xff),
        Error::TooLarge { .. }
    ));
    assert!(matches!(
        refused(&|file| file.truncate(9)),
        Error::Truncated(_)
    ));
    assert!(matches!(refused(&Vec::clear), Error::Truncated(_)));
    refused(&|file| {
        file.remove(0);
    });
    refused(&|file| file.push(0));
    refused(&|file| file.truncate(len / 2));
}

/// Directories whose checksum is right and whose numbers contradict each other.
#[test]
fn contradictions_are_refused() {
    let file = sample();
    let read = || ok(Directory::read(&file));
    let refused = |change: &dyn Fn(&mut Directory)| {
        let mut wrong = read();
        change(&mut wrong);
        let mut bytes = file[..read().end as usize].to_vec();
        ok(wrong.write(&mut bytes));
        assert!(Directory::read(&bytes).is_err());
    };
    refused(&|wrong| wrong.units[3].number += 1);
    refused(&|wrong| wrong.units[3].number = u32::MAX);
    // All of one stream moved into the next one's places.
    refused(&|wrong| {
        let first = wrong.units.iter_mut().filter(|unit| unit.stream == 0);
        first.for_each(|unit| unit.number += 1);
    });
    refused(&|wrong| wrong.units[3].stream = 3);
    refused(&|wrong| wrong.units[3].packed += 1);
    refused(&|wrong| wrong.units[3].unpacked = MOST as u32 + 1);
    refused(&|wrong| wrong.units[3].lines = wrong.units[3].unpacked / 4 + 1);
    refused(&|wrong| {
        let mut large = wrong.units.iter_mut();
        let large = large.find(|unit| unit.unpacked as usize / LEAST > LINES);
        some(large).lines = LINES as u32 + 1;
    });
    refused(&|wrong| wrong.streams[2].0 = uid(1));
    refused(&|wrong| wrong.streams.swap(0, 1));
    refused(&|wrong| wrong.frequent.push(1 << 31));
}

#[test]
fn a_key_is_in_one_bucket_or_none() {
    let file = sample();
    let read = ok(Directory::read(&file));
    let units = read.units.len();
    let mut keys = 0;
    for (number, bucket) in read.buckets.iter().enumerate() {
        let (at, bytes) = read.bucket(bucket.key).unwrap_or_default();
        assert_eq!(at, bucket.at);
        assert!(bytes as usize >= BUCKET || number + 1 == read.buckets.len());
        let content = &file[at as usize..(at + bytes) as usize];
        assert!(ok(find(content, bucket.key, units)).is_some_and(|set| set.count() > 0));
        // One that lies between two that are there.
        let after = read
            .buckets
            .get(number + 1)
            .map_or(u32::MAX, |next| next.key);
        let absent = (bucket.key..after).filter(|key| {
            assert_eq!(read.bucket(*key), Some((at, bytes)));
            matches!(find(content, *key, units), Ok(None))
        });
        keys += absent.take(20).count();
        let mut damaged = content.to_vec();
        damaged[bytes as usize / 2] ^= 4;
        assert!(find(&damaged, bucket.key, units).is_err());
    }
    assert!(keys > 900);
    let first = read.buckets[0].key;
    assert!(first == 0 || read.bucket(first - 1).is_none());
    assert!(find(&[], 0, units).is_err());
}

/// A file may not hold more of its directory than its units give reason for.
#[test]
fn a_directory_of_nothing_is_refused() {
    let write = |directory: &Directory| {
        let mut file = vec![0; directory.end as usize];
        ok(directory.write(&mut file));
        Directory::read(&file).map(|read| read.resident())
    };
    let stems = |count: u32| Directory {
        frequent: (0..count).collect(),
        ..Directory::default()
    };
    assert!(write(&stems(1 << 19)).is_ok_and(|bytes| bytes < 3 << 20));
    assert!(write(&stems((1 << 19) + 1)).is_err());
    let buckets = |bytes: u32| Directory {
        buckets: (0..100)
            .map(|key| Bucket {
                key,
                at: key * bytes,
            })
            .collect(),
        end: 100 * bytes,
        ..Directory::default()
    };
    assert!(write(&buckets(BUCKET as u32)).is_ok());
    assert!(write(&buckets(BUCKET as u32 - 1)).is_err());
    assert!(write(&buckets(1 << 17)).is_err());
}
