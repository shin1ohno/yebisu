//! Digits as a keyboard sends them.
use super::*;

#[test]
fn full_width_digits_are_digits() {
    for (key, want) in [
        ("1", Some(1)),
        ("9", Some(9)),
        ("２", Some(2)),
        ("０", None),
        ("0", None),
        ("a", None),
        ("12", None),
        ("²", None),
    ] {
        assert_eq!(digit(key), want, "{key}");
    }
}
