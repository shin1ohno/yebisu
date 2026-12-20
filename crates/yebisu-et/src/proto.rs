//! EternalTerminal's messages, hand-derived from its proto2 files at et-v7.1.1
//! (ET:proto/ET.proto, ET:proto/ETerminal.proto, commit a8318ca) with prost's
//! derive: no build script and no protoc. `scripts/et-vectors.py --check`
//! compares every tag, type and label below with those files, and
//! tests/proto.rs checks the encodings against bytes built from them.
//!
//! Each message keeps only the fields this client writes or reads; prost skips
//! unknown fields when decoding. ET's enums travel as int32 here (the same
//! varint on the wire) and are converted by [`ConnectStatus::from_wire`].
//!
//! The packet type sits outside the MAC (ET:src/base/Packet.hpp:80-85), so
//! [`ServerPacket::decode`] treats a payload that does not decode as its type
//! as a loss, never as something to skip (docs/et-transport.md, T15).

use prost::Message;

use crate::secret::ClientId;
use crate::{Error, Result};

/// ET's protocol version (ET:src/base/Headers.hpp:210).
pub const PROTOCOL_VERSION: i32 = 6;
/// TerminalInfo.commandversion of a kill request (ET:src/base/Headers.hpp:213).
pub const SESSION_KILL_COMMAND_VERSION: i32 = 1;
/// The keep-alive payload etserver sends once a killed session has ended
/// (ET:src/base/Headers.hpp:214, ET:src/terminal/TerminalServer.cpp:742-743).
pub const SESSION_KILL_ACK: &[u8] = b"ET_SESSION_KILLED_V1";
/// TerminalInfo.Command.KILL_SESSION (ET:proto/ETerminal.proto:36-39).
const KILL_SESSION: i32 = 1;

/// The type byte of a packet (ET:proto/ET.proto:5-10,
/// ET:proto/ETerminal.proto:7-20). Only the types this client sends or accepts:
/// any other byte is [`Error::UnknownPacketType`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketType {
    /// KEEP_ALIVE: the liveness probe and its echo.
    KeepAlive,
    /// TERMINAL_BUFFER: input to, or output from, the session's command.
    TerminalBuffer,
    /// TERMINAL_INFO: here only the kill request.
    TerminalInfo,
    /// TERMINAL_EXIT_STATUS: the command's status, sent once at the end.
    TerminalExitStatus,
    /// INITIAL_RESPONSE: etserver's answer to the InitialPayload.
    InitialResponse,
    /// INITIAL_PAYLOAD: the session's start-up request.
    InitialPayload,
}

impl PacketType {
    /// The byte on the wire.
    pub const fn byte(self) -> u8 {
        match self {
            Self::KeepAlive => 0,
            Self::TerminalBuffer => 1,
            Self::TerminalInfo => 2,
            Self::TerminalExitStatus => 12,
            Self::InitialResponse => 252,
            Self::InitialPayload => 253,
        }
    }

    /// The type a wire byte names, if this client knows it.
    pub fn from_byte(byte: u8) -> Result<Self> {
        match byte {
            0 => Ok(Self::KeepAlive),
            1 => Ok(Self::TerminalBuffer),
            2 => Ok(Self::TerminalInfo),
            12 => Ok(Self::TerminalExitStatus),
            252 => Ok(Self::InitialResponse),
            253 => Ok(Self::InitialPayload),
            other => Err(Error::UnknownPacketType(other)),
        }
    }
}

/// ConnectStatus (ET:proto/ET.proto:21-27).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectStatus {
    /// NEW_CLIENT: the first connection of a session.
    NewClient,
    /// RETURNING_CLIENT: a reconnection to a live session.
    ReturningClient,
    /// INVALID_KEY: an unknown client id or a failed proof.
    InvalidKey,
    /// MISMATCHED_PROTOCOL: another protocol version.
    MismatchedProtocol,
    /// RETRY_LATER: etserver is recovering after a restart.
    RetryLater,
}

impl ConnectStatus {
    /// The enum value on the wire.
    pub const fn wire(self) -> i32 {
        match self {
            Self::NewClient => 1,
            Self::ReturningClient => 2,
            Self::InvalidKey => 3,
            Self::MismatchedProtocol => 4,
            Self::RetryLater => 5,
        }
    }

    /// The status a wire value names.
    pub fn from_wire(value: i32) -> Result<Self> {
        match value {
            1 => Ok(Self::NewClient),
            2 => Ok(Self::ReturningClient),
            3 => Ok(Self::InvalidKey),
            4 => Ok(Self::MismatchedProtocol),
            5 => Ok(Self::RetryLater),
            other => Err(Error::UnknownConnectStatus(other)),
        }
    }
}

/// ConnectRequest (ET:proto/ET.proto:12-19).
#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct ConnectRequest {
    #[prost(string, optional, tag = "1")]
    pub client_id: Option<String>,
    #[prost(int32, optional, tag = "2")]
    pub version: Option<i32>,
    #[prost(bool, optional, tag = "3")]
    pub reset_intent: Option<bool>,
    #[prost(bool, optional, tag = "4")]
    pub supports_challenge: Option<bool>,
}

impl ConnectRequest {
    /// The request ClientConnection::connectHandshake sends
    /// (ET:src/base/ClientConnection.cpp:141-147). This client never reattaches
    /// a saved session, so resetIntent is false, and it always asks for the
    /// challenge.
    pub fn new(client_id: &ClientId) -> Self {
        Self {
            client_id: Some(client_id.as_str().to_owned()),
            version: Some(PROTOCOL_VERSION),
            reset_intent: Some(false),
            supports_challenge: Some(true),
        }
    }
}

/// Without the client id, which is the material of a takeover (T9).
impl std::fmt::Debug for ConnectRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConnectRequest")
            .field("version", &self.version)
            .field("reset_intent", &self.reset_intent)
            .field("supports_challenge", &self.supports_challenge)
            .finish_non_exhaustive()
    }
}

/// ConnectResponse (ET:proto/ET.proto:29-41). The first answer to a known
/// client carries only authChallenge; the final one carries status and the
/// reset decision with its proof (ET:src/base/ServerConnection.cpp:177-190,
/// :262-267).
#[derive(Clone, PartialEq, Message)]
pub struct ConnectResponse {
    #[prost(int32, optional, tag = "1")]
    pub status: Option<i32>,
    #[prost(string, optional, tag = "2")]
    pub error: Option<String>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub auth_challenge: Option<Vec<u8>>,
    #[prost(bool, optional, tag = "4")]
    pub reset_required: Option<bool>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub reset_proof: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "6")]
    pub reset_salt: Option<Vec<u8>>,
}

/// ConnectAuth (ET:proto/ET.proto:43-46).
#[derive(Clone, PartialEq, Message)]
pub struct ConnectAuth {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub proof: Option<Vec<u8>>,
}

/// SequenceHeader (ET:proto/ET.proto:48-56).
#[derive(Clone, PartialEq, Message)]
pub struct SequenceHeader {
    #[prost(int32, optional, tag = "1")]
    pub sequence_number: Option<i32>,
    #[prost(bool, optional, tag = "2")]
    pub reset: Option<bool>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub reset_salt: Option<Vec<u8>>,
}

/// CatchupBuffer (ET:proto/ET.proto:58-60): serialized packets, oldest first.
#[derive(Clone, PartialEq, Message)]
pub struct CatchupBuffer {
    #[prost(bytes = "vec", repeated, tag = "1")]
    pub buffer: Vec<Vec<u8>>,
}

/// TerminalBuffer (ET:proto/ETerminal.proto:22-27).
#[derive(Clone, PartialEq, Message)]
pub struct TerminalBuffer {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub buffer: Option<Vec<u8>>,
    #[prost(bool, optional, tag = "2")]
    pub is_stderr: Option<bool>,
}

/// TerminalExitStatus (ET:proto/ETerminal.proto:30-33).
#[derive(Clone, PartialEq, Message)]
pub struct TerminalExitStatus {
    #[prost(int32, optional, tag = "1")]
    pub exitcode: Option<i32>,
}

/// TerminalInfo (ET:proto/ETerminal.proto:35-48), the kill request's fields.
#[derive(Clone, PartialEq, Message)]
pub struct TerminalInfo {
    #[prost(int32, optional, tag = "6")]
    pub command: Option<i32>,
    #[prost(int32, optional, tag = "7")]
    pub commandversion: Option<i32>,
}

/// InitialPayload (ET:proto/ETerminal.proto:82-99), the pipe session's fields.
#[derive(Clone, PartialEq, Message)]
pub struct InitialPayload {
    #[prost(bool, optional, tag = "4")]
    pub no_pty: Option<bool>,
    #[prost(string, optional, tag = "5")]
    pub command: Option<String>,
    #[prost(bool, optional, tag = "6")]
    pub supports_exit_status: Option<bool>,
    #[prost(int32, optional, tag = "8")]
    pub disconnect_timeout_seconds: Option<i32>,
}

impl InitialPayload {
    /// A session that runs `command` on pipes, without a pty or a login shell
    /// (ET:src/terminal/PipeUserTerminalUnix.hpp:82-87), reports its exit
    /// status, and is closed by etserver after `disconnect_timeout_seconds`
    /// without a client (decision D5).
    pub fn pipe(command: String, disconnect_timeout_seconds: i32) -> Self {
        Self {
            no_pty: Some(true),
            command: Some(command),
            supports_exit_status: Some(true),
            disconnect_timeout_seconds: Some(disconnect_timeout_seconds),
        }
    }
}

/// InitialResponse (ET:proto/ETerminal.proto:101-103).
#[derive(Clone, PartialEq, Message)]
pub struct InitialResponse {
    #[prost(string, optional, tag = "1")]
    pub error: Option<String>,
}

/// A packet this client sends, before it is sealed. No Debug: input may be a
/// password typed into the remote command.
pub enum ClientPacket<'a> {
    /// The liveness probe (ET:src/terminal/TerminalClient.cpp:695).
    KeepAlive,
    /// Bytes for the command's standard input.
    Input(&'a [u8]),
    /// End the session (ET:src/terminal/TerminalClient.cpp:438-443).
    KillSession,
    /// Start the session.
    InitialPayload(&'a InitialPayload),
}

impl ClientPacket<'_> {
    /// The packet's type byte.
    pub const fn kind(&self) -> PacketType {
        match self {
            Self::KeepAlive => PacketType::KeepAlive,
            Self::Input(_) => PacketType::TerminalBuffer,
            Self::KillSession => PacketType::TerminalInfo,
            Self::InitialPayload(_) => PacketType::InitialPayload,
        }
    }

    /// The payload to seal.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::KeepAlive => Vec::new(),
            Self::Input(bytes) => TerminalBuffer {
                buffer: Some(bytes.to_vec()),
                is_stderr: None,
            }
            .encode_to_vec(),
            Self::KillSession => TerminalInfo {
                command: Some(KILL_SESSION),
                commandversion: Some(SESSION_KILL_COMMAND_VERSION),
            }
            .encode_to_vec(),
            Self::InitialPayload(payload) => payload.encode_to_vec(),
        }
    }
}

/// A decrypted packet from etserver, decoded by its type.
#[derive(PartialEq, Eq)]
pub enum ServerPacket {
    /// The echo of a keep-alive (ET:src/terminal/TerminalServer.cpp:603-608).
    KeepAlive,
    /// The kill request's acknowledgement: the session has ended.
    SessionKilled,
    /// The command's standard output.
    Stdout(Vec<u8>),
    /// The command's standard error, kept apart from the framed stream
    /// (ET:src/terminal/UserTerminalHandlerUnix.cpp:37-60).
    Stderr(Vec<u8>),
    /// The command's exit status.
    ExitStatus(i32),
    /// etserver's answer to the InitialPayload; an error ends the session.
    InitialResponse { error: Option<String> },
}

impl ServerPacket {
    /// Decodes a decrypted payload by its type byte. Neither the type nor the
    /// encryption flag is authenticated, so a payload that does not fit its
    /// type is an error: a keep-alive must be empty or the kill ack, a buffer
    /// must carry its bytes and an exit status its code, and a type only a
    /// client sends is refused.
    pub fn decode(kind: PacketType, payload: &[u8]) -> Result<Self> {
        match kind {
            PacketType::KeepAlive => match payload {
                [] => Ok(Self::KeepAlive),
                SESSION_KILL_ACK => Ok(Self::SessionKilled),
                other => Err(Error::KeepAlivePayload(other.len())),
            },
            PacketType::TerminalBuffer => {
                let decoded = TerminalBuffer::decode(payload)?;
                let bytes = decoded.buffer.ok_or(Error::MissingField {
                    message: "TerminalBuffer",
                    field: "buffer",
                })?;
                Ok(match decoded.is_stderr {
                    Some(true) => Self::Stderr(bytes),
                    Some(false) | None => Self::Stdout(bytes),
                })
            }
            PacketType::TerminalExitStatus => {
                let code =
                    TerminalExitStatus::decode(payload)?
                        .exitcode
                        .ok_or(Error::MissingField {
                            message: "TerminalExitStatus",
                            field: "exitcode",
                        })?;
                Ok(Self::ExitStatus(code))
            }
            PacketType::InitialResponse => Ok(Self::InitialResponse {
                error: InitialResponse::decode(payload)?.error,
            }),
            PacketType::TerminalInfo | PacketType::InitialPayload => {
                Err(Error::UnexpectedPacket(kind.byte()))
            }
        }
    }
}

/// Lengths only: terminal bytes and error text stay out of logs.
impl std::fmt::Debug for ServerPacket {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KeepAlive => formatter.write_str("KeepAlive"),
            Self::SessionKilled => formatter.write_str("SessionKilled"),
            Self::Stdout(bytes) => write!(formatter, "Stdout({} bytes)", bytes.len()),
            Self::Stderr(bytes) => write!(formatter, "Stderr({} bytes)", bytes.len()),
            Self::ExitStatus(code) => write!(formatter, "ExitStatus({code})"),
            Self::InitialResponse { error } => write!(
                formatter,
                "InitialResponse {{ error: {} }}",
                if error.is_some() { "Some(..)" } else { "None" }
            ),
        }
    }
}
