//! The crate root error: every fallible call in yebisu-et returns [`Result`].
//!
//! No variant carries key material, a client id, a proof or decrypted bytes,
//! so printing an error cannot leak a session secret (docs/et-transport.md,
//! threat T1). On an established connection every error is a loss: the caller
//! drops the connection and reconnects or falls back to SSH.

use crate::proto::ConnectStatus;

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
    /// A data packet above this client's cap, which is lower than ET's.
    #[error("data packet of {length} bytes exceeds the {max}-byte cap")]
    DataPacketTooLarge { length: usize, max: usize },
    /// A CatchupBuffer above this client's memory budget.
    #[error("catchup of {length} bytes exceeds the {budget}-byte budget")]
    CatchupTooLarge { length: usize, budget: usize },
    /// A CatchupBuffer that is not a list of serialized packets.
    #[error("catchup buffer is malformed")]
    CatchupEncoding,
    /// A first answer without the auth challenge this client asks for.
    #[error("connect response has no auth challenge")]
    MissingChallenge,
    /// A final answer that refuses the connection.
    #[error("etserver refused the connection: {0:?}")]
    Refused(ConnectStatus),
    /// RETRY_LATER: etserver is recovering after a restart.
    #[error("etserver asks to retry later")]
    RetryLater,
    /// A proven final answer that this attempt cannot use.
    #[error("connect status {status:?} with resetRequired {reset_required} is unusable here")]
    UnexpectedStatus {
        status: ConnectStatus,
        reset_required: bool,
    },
    /// A SequenceHeader that asks for a reset this client never makes.
    #[error("sequence header asks for a reset")]
    UnexpectedReset,
    /// A SequenceHeader with a negative sequence number.
    #[error("sequence header carries {0}")]
    NegativeSequence(i32),
    /// A peer that claims more of this client's packets than it sent.
    #[error("peer claims {claimed} packets, but {sent} were sent")]
    SequenceAhead { claimed: u64, sent: u64 },
    /// A peer that wants packets this client no longer keeps.
    #[error("peer wants packets from {wanted}, but the backup starts at {kept}")]
    CatchupUnavailable { wanted: u64, kept: u64 },
    /// A packet out of the session's order: anything before INITIAL_RESPONSE,
    /// or a second INITIAL_RESPONSE.
    #[error("packet type {0} is out of order")]
    OutOfOrder(u8),
    /// etserver could not start the command. The text stays out of the error.
    #[error("etserver could not start the session")]
    InitialResponse,
    /// A keep-alive went unanswered for a whole interval.
    #[error("keep-alive unanswered")]
    KeepAliveMissed,
    /// The peer did not finish the handshake or recovery in time.
    #[error("handshake timed out")]
    HandshakeTimeout,
    /// RETRY_LATER answered too many attempts in a row.
    #[error("etserver asked to retry later {0} times in a row")]
    RetryLimit(u32),
    /// The socket closed.
    #[error("connection closed")]
    Closed,
    /// The session has ended.
    #[error("session has ended")]
    Ended,
    /// A socket error.
    #[error("socket error: {0}")]
    Io(#[from] std::io::Error),
    /// etterminal's output has no valid `IDPASSKEY:` line.
    #[error("etterminal output has no valid IDPASSKEY line")]
    IdPasskey,
    /// etterminal printed more than the bound before its `IDPASSKEY:` line.
    #[error("etterminal printed more than {0} bytes before IDPASSKEY")]
    BootstrapOutput(usize),
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;
