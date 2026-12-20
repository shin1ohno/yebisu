//! Filler bytes, the same as `pattern` in scripts/et-vectors.py.

/// `length` bytes of `(i * 7 + 3) % 251`.
pub fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|i| ((i * 7 + 3) % 251) as u8).collect()
}
