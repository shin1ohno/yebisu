use super::*;

fn round<T>(
    write: impl FnOnce(&mut Vec<u8>),
    read: impl FnOnce(&mut Reader<'_>) -> Result<T>,
) -> T {
    let mut out = Vec::new();
    write(&mut out);
    let mut reader = Reader::new(&out);
    let value = read(&mut reader).unwrap_or_else(|error| panic!("{error}"));
    assert!(reader.is_empty());
    value
}

#[test]
fn numbers_round_trip_at_every_width() {
    for value in (0..64).flat_map(|bit| {
        let edge = 1_u64 << bit;
        [edge - 1, edge, edge | 1]
    }) {
        assert_eq!(round(|out| out.number(value), |r| r.number("n")), value);
        for signed in [value.cast_signed(), value.cast_signed().wrapping_neg()] {
            assert_eq!(round(|out| out.signed(signed), |r| r.signed("n")), signed);
        }
    }
    assert_eq!(
        round(|out| out.number(u64::MAX), |r| r.number("n")),
        u64::MAX
    );
}

#[test]
fn a_number_has_one_spelling() {
    for bad in [&[0x80, 0x00][..], &[0xff; 9], &[0xff; 11]] {
        assert!(Reader::new(bad).number("n").is_err(), "{bad:?}");
    }
    let mut over = [0xff; 10];
    over[9] = 0x02;
    assert!(matches!(
        Reader::new(&over).number("n"),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn a_length_is_checked_before_it_is_used() {
    let mut huge = Vec::new();
    huge.number(u64::MAX);
    assert!(matches!(
        Reader::new(&huge).bytes(1 << 20, "payload"),
        Err(Error::TooLarge {
            limit: 1_048_576,
            ..
        })
    ));
    let mut short = Vec::new();
    short.number(10);
    short.extend_from_slice(b"abc");
    assert!(matches!(
        Reader::new(&short).bytes(1 << 20, "payload"),
        Err(Error::Truncated("payload"))
    ));
}

#[test]
fn optional_values_and_text() {
    for value in [None, Some("日本語".to_owned())] {
        let read = round(
            |out| out.optional(value.as_deref(), |out, text| out.text(text)),
            |r| r.optional("t", |r| r.text(64, "t").map(str::to_owned)),
        );
        assert_eq!(read, value);
    }
    assert!(Reader::new(&[2]).optional("t", |r| r.byte("t")).is_err());
    assert!(Reader::new(&[1, 0xff]).text(8, "t").is_err());
}
