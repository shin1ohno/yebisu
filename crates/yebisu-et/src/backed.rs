//! Sequence and catchup recovery, as ET:src/base/Connection.cpp:119-216,
//! ET:src/base/BackedWriter.cpp and ET:src/base/BackedReader.cpp do it, with
//! this client's tighter bounds and without IO.
//!
//! - Each side counts the packets it has opened. After a reconnection's
//!   handshake both sides send that count in a SequenceHeader, and each sends
//!   back, in a CatchupBuffer, the packets the other has not opened yet.
//!   etserver writes its catchup first and the client reads it before writing
//!   its own (ET:src/base/Connection.cpp:191-195).
//! - A sent packet stays in a [`Backup`] until it is trimmed; a peer that
//!   wants a trimmed packet, or claims more than was sent, ends the session.
//! - A [`Receiver`] counts a packet only once it authenticates, decodes as
//!   its type and fits the session's order, so a rewritten type or flag
//!   (outside the MAC, T15) leaves the count where it was and the next
//!   recovery asks for the genuine packet again (T13).
//!
//! Bounds (docs/et-transport.md, "Wire facts"): a data packet is at most
//! [`MAX_DATA_PACKET`], a CatchupBuffer at most [`CATCHUP_BUDGET`], and the
//! backup at most [`BACKUP_LIMIT`].

use std::collections::VecDeque;

use prost::Message;

use crate::crypto::Opener;
use crate::proto::{CatchupBuffer, SequenceHeader, ServerPacket};
use crate::wire::{
    Limit, MESSAGE_PREFIX_LEN, PACKET_PREFIX_LEN, SealedPacket, Split, frame_message,
    split_message, split_packet,
};
use crate::{Error, Result};

/// The longest serialized packet this client accepts, far below ET's 128 MiB
/// (ET:src/base/BackedReader.cpp:79-80). etterminal reads a pipe session's
/// output 16 KiB at a time (ET:src/terminal/UserTerminalHandlerUnix.cpp:295-296,
/// :394, :433), so etserver's packets stay near 16.4 KiB.
pub const MAX_DATA_PACKET: usize = 1024 * 1024;
/// The largest CatchupBuffer this client accepts. etserver may hold up to
/// 64 MiB plus a disconnect buffer (ET:src/base/BackedWriter.hpp:31-34), but
/// Herdr 2 stops writing to a reader that is gone after a few MiB of credit,
/// so a larger catchup ends the session rather than the app.
pub const CATCHUP_BUDGET: usize = 32 * 1024 * 1024;
/// The bytes of sent packets this client keeps for etserver's next recovery.
/// Older packets are trimmed while a socket is attached, as ET does
/// (ET:src/base/BackedWriter.cpp:37-40).
pub const BACKUP_LIMIT: usize = 8 * 1024 * 1024;

/// The protobuf key of CatchupBuffer.buffer: field 1, length-delimited.
const CATCHUP_ENTRY_KEY: u8 = 0x0a;
/// The longest varint a u64 needs.
const VARINT_MAX_LEN: usize = 10;

/// Finds the data packet frame at the start of `buf`, refusing a declared
/// length above [`MAX_DATA_PACKET`] before any of its body arrives.
pub fn split_data_packet(buf: &[u8]) -> Result<Split<'_>> {
    if let Some(prefix) = buf.first_chunk::<PACKET_PREFIX_LEN>() {
        let length = usize::try_from(u32::from_be_bytes(*prefix)).unwrap_or(usize::MAX);
        if length > MAX_DATA_PACKET {
            return Err(Error::DataPacketTooLarge {
                length,
                max: MAX_DATA_PACKET,
            });
        }
    }
    split_packet(buf)
}

/// Finds the CatchupBuffer frame at the start of `buf`, refusing a declared
/// length above [`CATCHUP_BUDGET`] before any of its body arrives.
pub fn split_catchup(buf: &[u8]) -> Result<Split<'_>> {
    if let Some(prefix) = buf.first_chunk::<MESSAGE_PREFIX_LEN>()
        && let Ok(length) = usize::try_from(i64::from_le_bytes(*prefix))
        && length > CATCHUP_BUDGET
    {
        return Err(Error::CatchupTooLarge {
            length,
            budget: CATCHUP_BUDGET,
        });
    }
    split_message(buf, Limit::Catchup)
}

/// The entry of a CatchupBuffer body that starts at `offset`, and the offset
/// after it; `None` at the end. Entries are read one at a time, in place, so
/// a catchup costs its frame and one entry, not a decoded copy of every
/// entry. Any field other than `buffer` is malformed: etserver writes only
/// that one (ET:src/base/Connection.cpp:183-188).
pub fn catchup_entry(body: &[u8], offset: usize) -> Result<Option<(&[u8], usize)>> {
    let rest = body.get(offset..).ok_or(Error::CatchupEncoding)?;
    let Some((&key, rest)) = rest.split_first() else {
        return Ok(None);
    };
    if key != CATCHUP_ENTRY_KEY {
        return Err(Error::CatchupEncoding);
    }
    let (length, rest) = varint(rest)?;
    let length = usize::try_from(length).map_err(|_| Error::CatchupEncoding)?;
    if length > MAX_DATA_PACKET {
        return Err(Error::DataPacketTooLarge {
            length,
            max: MAX_DATA_PACKET,
        });
    }
    let entry = rest.get(..length).ok_or(Error::CatchupEncoding)?;
    Ok(Some((entry, body.len() - rest.len() + length)))
}

/// A protobuf varint and the bytes after it.
fn varint(bytes: &[u8]) -> Result<(u64, &[u8])> {
    let mut value = 0_u64;
    for (index, byte) in bytes.iter().take(VARINT_MAX_LEN).enumerate() {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            let rest = bytes.get(index + 1..).ok_or(Error::CatchupEncoding)?;
            return Ok((value, rest));
        }
    }
    Err(Error::CatchupEncoding)
}

/// The framed SequenceHeader that reports `opened` packets, without a reset
/// (ET:src/base/Connection.cpp:141-150).
pub fn sequence_header(opened: u64) -> Result<Vec<u8>> {
    let sequence_number = i32::try_from(opened).map_err(|_| Error::CounterExhausted)?;
    let header = SequenceHeader {
        sequence_number: Some(sequence_number),
        reset: None,
        reset_salt: None,
    };
    frame_message(&header.encode_to_vec(), Limit::Handshake)
}

/// The packet count in etserver's SequenceHeader. A reset or a salt is
/// refused: this client never asks for one (ET:src/base/Connection.cpp:179-181).
pub fn read_sequence_header(body: &[u8]) -> Result<u64> {
    let header = SequenceHeader::decode(body)?;
    if header.reset.unwrap_or(false) || header.reset_salt.is_some_and(|salt| !salt.is_empty()) {
        return Err(Error::UnexpectedReset);
    }
    let sequence_number = header.sequence_number.ok_or(Error::MissingField {
        message: "SequenceHeader",
        field: "sequence_number",
    })?;
    u64::try_from(sequence_number).map_err(|_| Error::NegativeSequence(sequence_number))
}

/// The packets this client has sent, kept for etserver's next recovery.
#[derive(Default)]
pub struct Backup {
    /// Serialized packets, oldest first; the last one is packet `sent`.
    packets: VecDeque<Vec<u8>>,
    bytes: usize,
    sent: u64,
}

impl Backup {
    /// Keeps the next sent packet and trims the oldest beyond
    /// [`BACKUP_LIMIT`].
    pub fn push(&mut self, packet: &SealedPacket) {
        let serialized = packet.serialize();
        self.bytes += serialized.len();
        self.packets.push_back(serialized);
        self.sent += 1;
        while self.bytes > BACKUP_LIMIT
            && let Some(oldest) = self.packets.pop_front()
        {
            self.bytes -= oldest.len();
        }
    }

    /// Packets sent so far.
    pub fn sent(&self) -> u64 {
        self.sent
    }

    /// Bytes kept.
    pub fn kept_bytes(&self) -> usize {
        self.bytes
    }

    /// The framed CatchupBuffer for a peer that has opened `claimed` of this
    /// client's packets (ET:src/base/BackedWriter.cpp:87-111).
    pub fn catchup(&self, claimed: u64) -> Result<Vec<u8>> {
        let sent = self.sent;
        let missing = sent
            .checked_sub(claimed)
            .ok_or(Error::SequenceAhead { claimed, sent })?;
        let kept = u64::try_from(self.packets.len()).unwrap_or(u64::MAX);
        let first_kept = sent.saturating_sub(kept) + 1;
        let skip = kept.checked_sub(missing).ok_or(Error::CatchupUnavailable {
            wanted: claimed + 1,
            kept: first_kept,
        })?;
        let skip = usize::try_from(skip).unwrap_or(usize::MAX);
        let buffer = CatchupBuffer {
            buffer: self.packets.iter().skip(skip).cloned().collect(),
        };
        frame_message(&buffer.encode_to_vec(), Limit::Catchup)
    }
}

/// Opens etserver's packets in order and counts the ones it accepts.
pub struct Receiver {
    opener: Opener,
    started: bool,
}

impl Receiver {
    /// A receiver for a session that has not started yet.
    pub fn new(opener: Opener) -> Self {
        Self {
            opener,
            started: false,
        }
    }

    /// Packets accepted so far: the count a SequenceHeader reports.
    pub fn opened(&self) -> u64 {
        self.opener.opened()
    }

    /// Whether etserver's INITIAL_RESPONSE has arrived.
    pub fn started(&self) -> bool {
        self.started
    }

    /// Opens and decodes one serialized packet, a frame body or a catchup
    /// entry. etserver answers the InitialPayload before anything else
    /// (ET:src/terminal/TerminalServer.cpp:417-418) and only once, so the
    /// first packet must be INITIAL_RESPONSE and no later one may be: an
    /// empty payload decodes both as KEEP_ALIVE and as an INITIAL_RESPONSE
    /// without error, and the type byte that tells them apart has no MAC.
    pub fn open(&mut self, serialized: &[u8]) -> Result<ServerPacket> {
        let packet = SealedPacket::parse(serialized)?;
        let kind = packet.kind();
        let started = self.started;
        let decoded = self.opener.open_with(&packet, |plaintext| {
            let decoded = ServerPacket::decode(kind, plaintext)?;
            let initial = matches!(decoded, ServerPacket::InitialResponse { .. });
            if initial == started {
                return Err(Error::OutOfOrder(kind.byte()));
            }
            Ok(decoded)
        })?;
        self.started = true;
        Ok(decoded)
    }
}
