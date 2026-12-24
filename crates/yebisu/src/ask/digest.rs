//! The digest that names a question: SHA-256 over the bytes of its `card`
//! string, exactly as the host wrote them. It is never in a slot; yebisu
//! computes it from the string it parsed and drew.

/// Lower-case hex SHA-256.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}
