//! Why the rules could not be made ready. No variant carries a text that was
//! searched.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Recording without a key is refused: it would mean recording unmasked.
    #[error("the masking key is missing or empty")]
    KeyMissing,
    #[error("a masking rule of kind {kind} does not compile")]
    Rule {
        kind: &'static str,
        source: Box<regex::Error>,
    },
    #[error("the anchors of the masking rules do not compile")]
    Anchors,
    #[error("the rules of session search refused a text: {0}")]
    Redact(ccs_redact::Error),
    /// The leak checker could not read what it was given.
    #[error("cannot read a file to check it for leaks")]
    Read(#[source] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
