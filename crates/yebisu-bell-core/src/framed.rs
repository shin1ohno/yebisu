//! `label || 0x00 || len32(field) || field ...`: every hash and signature is
//! made over this layout, so no two different field lists share their bytes.

use sha2::{Digest as _, Sha256};

pub const CARD: &str = "yebisu-bell-card-v1";
pub const ANSWER: &str = "yebisu-bell-answer-v1";
pub const RECEIPT: &str = "yebisu-bell-receipt-v1";
pub const SESSION: &str = "yebisu-bell-session-v1";
pub const LINK: &str = "yebisu-bell-link-v1";
pub const ENDORSE: &str = "yebisu-bell-endorse-v1";

/// Builds framed bytes field by field.
#[derive(Clone, Debug)]
pub struct Framed(Vec<u8>);

impl Framed {
    pub fn new(label: &str) -> Self {
        let mut bytes = Vec::with_capacity(256);
        bytes.extend_from_slice(label.as_bytes());
        bytes.push(0);
        Self(bytes)
    }

    /// Fields are bounded far below 4 GiB by the size limits of their types;
    /// a longer one would saturate its length and never verify elsewhere.
    #[must_use]
    pub fn bytes(mut self, field: &[u8]) -> Self {
        let length = u32::try_from(field.len()).unwrap_or(u32::MAX);
        self.0.extend_from_slice(&length.to_be_bytes());
        self.0.extend_from_slice(field);
        self
    }

    #[must_use]
    pub fn text(self, field: &str) -> Self {
        self.bytes(field.as_bytes())
    }

    #[must_use]
    pub fn u8(self, field: u8) -> Self {
        self.bytes(&[field])
    }

    #[must_use]
    pub fn flag(self, field: bool) -> Self {
        self.u8(u8::from(field))
    }

    #[must_use]
    pub fn u64(self, field: u64) -> Self {
        self.bytes(&field.to_be_bytes())
    }

    /// The count of a list whose limit is far below 256.
    #[must_use]
    pub fn count(self, length: usize) -> Self {
        self.u8(u8::try_from(length).unwrap_or(u8::MAX))
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }

    pub fn sha256(self) -> [u8; 32] {
        sha256(&self.0)
    }
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
