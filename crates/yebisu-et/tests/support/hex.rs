//! Hex decoding for the known-answer vectors.

/// Decodes a hex string; any odd length or non-hex digit is an error.
pub fn hex(text: &str) -> Result<Vec<u8>, String> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return Err(format!("odd hex length {}", text.len()));
    }
    pairs
        .iter()
        .map(|pair| {
            std::str::from_utf8(pair)
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 16).ok())
                .ok_or_else(|| format!("bad hex digits {pair:?}"))
        })
        .collect()
}
