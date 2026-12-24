//! The crate root error. No variant carries question text, an answer or a key.

/// Why bytes from outside were refused, or a value could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A version other than 1.
    #[error("unsupported version")]
    Version,
    /// Not the lower-case hex of the expected length.
    #[error("{0} is not a valid identifier")]
    Identifier(&'static str),
    /// Not base64url without padding, or the wrong length.
    #[error("{0} is not valid base64url")]
    Encoding(&'static str),
    /// Longer than the contract allows, or empty where text is required.
    #[error("{0} is outside its size limit")]
    Size(&'static str),
    /// Control, bidirectional or zero-width characters where none may be.
    #[error("{0} contains characters that are not allowed")]
    Characters(&'static str),
    /// Fields that contradict each other.
    #[error("{0} is inconsistent")]
    Shape(&'static str),
    /// The digest does not match the shown content.
    #[error("the digest does not match the card")]
    Digest,
    /// Not a point on P-256.
    #[error("not a P-256 public key")]
    Key,
    /// A signature that does not verify.
    #[error("the signature does not verify")]
    Signature,
    /// Sealing failed.
    #[error("sealing failed")]
    Seal,
    /// Sealed bytes that this key or this purpose cannot open.
    #[error("the sealed bytes do not open")]
    Open,
    /// JSON that does not parse into the expected shape.
    #[error("not the expected JSON")]
    Json,
}

pub type Result<T> = std::result::Result<T, Error>;
