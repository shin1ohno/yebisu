//! Byte framing of the EternalTerminal 7.1.1 wire, for untrusted input: every
//! length is checked before a body is waited for, and no input panics.
//!
//! One TCP stream carries two framings:
//! - handshake and recovery messages (ConnectRequest to CatchupBuffer): an
//!   8-byte little-endian i64 length, then the protobuf
//!   (ET:src/base/SocketHandler.hpp:101-145);
//! - data packets after the handshake: a 4-byte big-endian length, then
//!   `[encryption flag][type][ciphertext]` (ET:src/base/BackedWriter.cpp:48-57,
//!   ET:src/base/BackedReader.cpp:52-84, ET:src/base/Packet.hpp:80-85).
//!
//! A CatchupBuffer entry is one serialized packet without a length
//! (ET:src/base/BackedWriter.cpp:105-106, ET:src/base/Connection.cpp:186-188).

use crate::proto::PacketType;
use crate::{Error, Result};

/// Bytes of a message frame's length.
pub const MESSAGE_PREFIX_LEN: usize = 8;
/// Bytes of a packet frame's length.
pub const PACKET_PREFIX_LEN: usize = 4;
/// The encryption flag and the type byte (ET:src/base/Packet.hpp:88).
pub const PACKET_HEADER_LEN: usize = 2;
/// The longest serialized packet a reader accepts
/// (ET:src/base/BackedReader.cpp:79-80, ET:src/base/SocketHandler.hpp:75).
pub const MAX_PACKET_LEN: usize = 128 * 1024 * 1024;
/// The Poly1305 tag in front of every ciphertext, crypto_secretbox_MACBYTES
/// (ET:src/base/CryptoHandler.cpp:196-199).
pub const TAG_LEN: usize = 16;

/// The longest message of a framing context
/// (ET:src/base/SocketHandler.hpp:74-85).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// ConnectRequest, ConnectResponse, ConnectAuth and SequenceHeader: 4 KiB.
    Handshake,
    /// CatchupBuffer: 144 MiB.
    Catchup,
}

impl Limit {
    /// The limit in bytes.
    pub const fn max(self) -> usize {
        match self {
            Self::Handshake => 4 * 1024,
            Self::Catchup => 144 * 1024 * 1024,
        }
    }
}

/// What a buffer starts with.
#[derive(Debug, PartialEq, Eq)]
pub enum Split<'a> {
    /// Not a whole frame yet: keep the bytes and read more.
    Incomplete,
    /// One whole frame: its body, and the bytes of the buffer it used.
    Frame { body: &'a [u8], used: usize },
}

/// Frames a handshake or recovery message.
pub fn frame_message(body: &[u8], limit: Limit) -> Result<Vec<u8>> {
    let max = limit.max();
    let oversize = Error::Oversize {
        length: body.len(),
        max,
    };
    if body.len() > max {
        return Err(oversize);
    }
    let length = i64::try_from(body.len()).map_err(|_| oversize)?;
    let mut frame = Vec::with_capacity(MESSAGE_PREFIX_LEN + body.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(body);
    Ok(frame)
}

/// Finds the message frame at the start of `buf`. A declared length outside
/// `0..=limit` is an error at once, before any of the body arrives.
pub fn split_message(buf: &[u8], limit: Limit) -> Result<Split<'_>> {
    let Some((prefix, rest)) = buf.split_first_chunk::<MESSAGE_PREFIX_LEN>() else {
        return Ok(Split::Incomplete);
    };
    let length = i64::from_le_bytes(*prefix);
    let max = limit.max();
    let declared = usize::try_from(length)
        .ok()
        .filter(|declared| *declared <= max)
        .ok_or(Error::MessageLength { length, max })?;
    Ok(match rest.get(..declared) {
        Some(body) => Split::Frame {
            body,
            used: MESSAGE_PREFIX_LEN + declared,
        },
        None => Split::Incomplete,
    })
}

/// Finds the packet frame at the start of `buf`. A declared length outside
/// 2 bytes..=128 MiB is an error at once, before any of the body arrives.
pub fn split_packet(buf: &[u8]) -> Result<Split<'_>> {
    let Some((prefix, rest)) = buf.split_first_chunk::<PACKET_PREFIX_LEN>() else {
        return Ok(Split::Incomplete);
    };
    let length = u32::from_be_bytes(*prefix);
    let declared = usize::try_from(length)
        .ok()
        .filter(|declared| (PACKET_HEADER_LEN..=MAX_PACKET_LEN).contains(declared))
        .ok_or(Error::PacketLength(length))?;
    Ok(match rest.get(..declared) {
        Some(body) => Split::Frame {
            body,
            used: PACKET_PREFIX_LEN + declared,
        },
        None => Split::Incomplete,
    })
}

/// A packet as it crosses the wire: its type and its crypto_secretbox_easy
/// ciphertext, tag first. Parsed packets always had the encryption flag set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedPacket {
    kind: PacketType,
    ciphertext: Vec<u8>,
}

impl SealedPacket {
    /// A packet the crypto layer just sealed.
    pub(crate) fn new(kind: PacketType, ciphertext: Vec<u8>) -> Self {
        Self { kind, ciphertext }
    }

    /// Parses a frame body or a CatchupBuffer entry. The encryption flag and
    /// the type are outside the MAC, so a flag other than 1 (etserver itself
    /// refuses 0, ET:src/base/Packet.hpp:42-50), an unknown type or a
    /// ciphertext shorter than its tag is an error.
    pub fn parse(serialized: &[u8]) -> Result<Self> {
        let Some((&[flag, kind], ciphertext)) = serialized.split_first_chunk::<PACKET_HEADER_LEN>()
        else {
            return Err(Error::ShortPacket(serialized.len()));
        };
        if flag != 1 {
            return Err(Error::EncryptionFlag(flag));
        }
        let kind = PacketType::from_byte(kind)?;
        if ciphertext.len() < TAG_LEN {
            return Err(Error::ShortCiphertext(ciphertext.len()));
        }
        Ok(Self {
            kind,
            ciphertext: ciphertext.to_vec(),
        })
    }

    /// The packet type.
    pub fn kind(&self) -> PacketType {
        self.kind
    }

    /// The ciphertext, tag first.
    pub fn ciphertext(&self) -> &[u8] {
        &self.ciphertext
    }

    /// The packet without a length, as a CatchupBuffer carries it
    /// (ET:src/base/Packet.hpp:80-85).
    pub fn serialize(&self) -> Vec<u8> {
        let mut serialized = Vec::with_capacity(PACKET_HEADER_LEN + self.ciphertext.len());
        serialized.push(1);
        serialized.push(self.kind.byte());
        serialized.extend_from_slice(&self.ciphertext);
        serialized
    }

    /// The packet with its length, as the data stream carries it.
    pub fn frame(&self) -> Result<Vec<u8>> {
        let serialized = self.serialize();
        let oversize = Error::Oversize {
            length: serialized.len(),
            max: MAX_PACKET_LEN,
        };
        if serialized.len() > MAX_PACKET_LEN {
            return Err(oversize);
        }
        let length = u32::try_from(serialized.len()).map_err(|_| oversize)?;
        let mut frame = Vec::with_capacity(PACKET_PREFIX_LEN + serialized.len());
        frame.extend_from_slice(&length.to_be_bytes());
        frame.extend_from_slice(&serialized);
        Ok(frame)
    }
}
