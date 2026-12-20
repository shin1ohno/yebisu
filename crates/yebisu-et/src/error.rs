//! The crate root error: every fallible call in yebisu-et returns [`Result`].
//!
//! No variant carries key material, a client id, a proof or decrypted bytes,
//! so printing an error cannot leak a session secret (docs/et-transport.md,
//! threat T1). On an established connection every error is a loss: the caller
//! drops the connection and reconnects or falls back to SSH.

/// Why an EternalTerminal operation failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A handshake or recovery frame declares a length outside `0..=max`.
    #[error("message frame declares {length} bytes, outside 0..={max}")]
    MessageLength { length: i64, max: usize },
    /// A data packet frame declares a length outside 2 bytes..=128 MiB.
    #[error("packet frame declares {0} bytes, outside 2..=134217728")]
    PacketLength(u32),
    /// An outgoing message or packet is longer than its frame allows.
    #[error("{length} bytes exceed the {max}-byte frame limit")]
    Oversize { length: usize, max: usize },
    /// A serialized packet shorter than its two header bytes.
    #[error("serialized packet of {0} bytes is shorter than its 2-byte header")]
    ShortPacket(usize),
    /// A packet whose encryption flag, which no MAC covers, is not 1.
    #[error("packet encryption flag is {0}, not 1")]
    EncryptionFlag(u8),
    /// A packet type byte this client neither sends nor accepts.
    #[error("unknown packet type {0}")]
    UnknownPacketType(u8),
    /// A known packet type that a server never sends to a client.
    #[error("a server does not send packet type {0}")]
    UnexpectedPacket(u8),
    /// Ciphertext shorter than the 16-byte Poly1305 tag.
    #[error("ciphertext of {0} bytes is shorter than its 16-byte tag")]
    ShortCiphertext(usize),
    /// A protobuf payload that does not decode.
    #[error("protobuf payload does not decode: {0}")]
    Decode(#[from] prost::DecodeError),
    /// A message without a field this client requires.
    #[error("{message} has no {field}")]
    MissingField {
        message: &'static str,
        field: &'static str,
    },
    /// A ConnectResponse status outside ET.proto's ConnectStatus.
    #[error("unknown connect status {0}")]
    UnknownConnectStatus(i32),
    /// A keep-alive whose decrypted payload is neither empty nor the kill ack.
    #[error("keep-alive carries {0} unexpected bytes")]
    KeepAlivePayload(usize),
    /// A packet that fails Poly1305 authentication.
    #[error("packet failed authentication")]
    Authentication,
    /// The 64-bit packet counter of one direction is used up.
    #[error("packet counter exhausted")]
    CounterExhausted,
    /// A crypto primitive refused its input; unreachable with 32-byte keys.
    #[error("crypto primitive refused its input")]
    Primitive,
    /// An auth challenge that is not 32 bytes.
    #[error("auth challenge of {0} bytes, not 32")]
    ChallengeLength(usize),
    /// A reset salt that disagrees with its reset decision.
    #[error("reset salt of {0} bytes disagrees with the reset decision")]
    ResetSalt(usize),
    /// A reset decision proof that does not verify.
    #[error("reset decision proof does not verify")]
    ResetProof,
    /// A passkey that is not 32 ASCII letters or digits.
    #[error("passkey is not 32 ASCII letters or digits")]
    Passkey,
    /// A client id that is not 16 ASCII letters or digits.
    #[error("client id is not 16 ASCII letters or digits")]
    ClientId,
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;
