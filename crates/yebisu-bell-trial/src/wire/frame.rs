use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest as _, Sha256};

/// `framed(label, f1, f2, ...)`: the label, a zero byte, then every field with
/// its length as a 32-bit big-endian number in front.
pub struct Frame(Vec<u8>);

impl Frame {
    pub fn new(label: &str) -> Self {
        let mut bytes = label.as_bytes().to_vec();
        bytes.push(0);
        Self(bytes)
    }

    pub fn bytes(mut self, field: &[u8]) -> Self {
        // Fields of a test run are far below 4 GiB; a longer one saturates and
        // then fails to verify instead of wrapping to a wrong length.
        let length = u32::try_from(field.len()).unwrap_or(u32::MAX);
        self.0.extend_from_slice(&length.to_be_bytes());
        self.0.extend_from_slice(field);
        self
    }

    pub fn text(self, field: &str) -> Self {
        self.bytes(field.as_bytes())
    }

    pub fn u8(self, value: u8) -> Self {
        self.bytes(&[value])
    }

    pub fn u64(self, value: u64) -> Self {
        self.bytes(&value.to_be_bytes())
    }

    /// A count that the contract writes as `u8(number of ...)`.
    pub fn count(self, value: usize) -> Self {
        self.u8(u8::try_from(value).unwrap_or(u8::MAX))
    }

    pub fn done(self) -> Vec<u8> {
        self.0
    }

    pub fn sha256(self) -> [u8; 32] {
        sha256(&self.0)
    }
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        for nibble in [byte >> 4, byte & 15] {
            out.push(char::from(DIGITS[usize::from(nibble)]));
        }
    }
    out
}

/// Lower-case hex of exactly `N` bytes; anything else is refused, upper case
/// included, because the contract allows one spelling only.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 {
        return None;
    }
    let mut out = [0; N];
    let (pairs, _) = text.as_bytes().as_chunks::<2>();
    for (slot, [high, low]) in out.iter_mut().zip(pairs) {
        *slot = (nibble(*high)? << 4) | nibble(*low)?;
    }
    Some(out)
}

fn nibble(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn unb64(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// The form in which Apple accepts `apns-id`.
pub fn uuid(id: &[u8; 16]) -> String {
    let text = hex(id);
    format!(
        "{}-{}-{}-{}-{}",
        &text[..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..]
    )
}

/// Accepts exactly Apple's canonical form: 8-4-4-4-12 lower-case hex digits.
pub fn from_uuid(text: &str) -> Option<[u8; 16]> {
    let dashes = [8, 13, 18, 23];
    if text.len() != 36 || dashes.iter().any(|at| text.as_bytes()[*at] != b'-') {
        return None;
    }
    unhex(&text.replace('-', ""))
}
