use super::*;
use crate::{Error, index::tests::Dice};

fn ok<T>(result: Result<T>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn round(units: &[u32], len: usize, may_be_coarse: bool) -> (Vec<u8>, Vec<u32>) {
    let mut bytes = Vec::new();
    pack(units, len, may_be_coarse, &mut bytes);
    bytes.push(0xaa);
    let mut from = Reader::new(&bytes);
    let list = ok(List::read(&mut from, len));
    assert_eq!((list.units, from.remaining()), (units.len(), 1));
    let set = ok(list.unpack(len));
    bytes.pop();
    (bytes, set.numbers().collect())
}

#[test]
fn every_density_comes_back() {
    let mut dice = Dice(5);
    for len in [1, 2, 15, 16, 17, 63, 64, 65, 700, 7_000, 20_001] {
        for one_in in [1, 2, 3, 9, 20, 300, 5_000] {
            let mut units: Vec<u32> = (0..len as u32).filter(|_| dice.once_in(one_in)).collect();
            if units.is_empty() {
                units.push(dice.below(len) as u32);
            }
            let (bytes, back) = round(&units, len, false);
            assert_eq!(back, units, "{len} {one_in}");
            assert!(bytes.len() <= len.div_ceil(8) + 4);
            // Coarse lists hold at least as much, and only neighbours more.
            let (bytes, back) = round(&units, len, true);
            assert!(units.iter().all(|unit| back.binary_search(unit).is_ok()));
            let near = |unit: u32| units.iter().any(|other| other / 16 == unit / 16);
            assert!(back.iter().step_by(7).all(|unit| near(*unit)));
            assert!(units.len() * 8 <= len || bytes.len() <= len.div_ceil(128) + 6);
        }
    }
}

#[test]
fn sets_meet() {
    let mut set = Set::full(130);
    assert_eq!((set.count(), set.numbers().last()), (130, Some(129)));
    let mut other = Set::empty(130);
    for at in [0, 64, 129, 130, 500] {
        other.set(at);
    }
    set.and(&other);
    assert_eq!(set.numbers().collect::<Vec<_>>(), [0, 64, 129]);
}

#[test]
fn any_bytes_are_a_list_or_an_error() {
    // No gram is listed without a unit.
    assert!((0..4).all(|form| List::read(&mut Reader::new(&[form, 0, 0]), 9).is_err()));
    let mut dice = Dice(11);
    let mut good = 0;
    for _ in 0..60_000 {
        let bytes: Vec<u8> = (0..dice.below(40)).map(|_| dice.below(256) as u8).collect();
        let len = dice.below(3_000) + 1;
        match List::read(&mut Reader::new(&bytes), len).and_then(|list| list.unpack(len)) {
            Ok(set) => {
                good += 1;
                assert!(set.numbers().all(|unit| (unit as usize) < len));
            }
            Err(Error::Invalid(_) | Error::Truncated(_) | Error::TooLarge { .. }) => {}
            Err(error) => panic!("{error}"),
        }
    }
    assert!(good > 1_000, "{good}");
}
