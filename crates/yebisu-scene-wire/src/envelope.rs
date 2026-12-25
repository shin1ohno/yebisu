//! The envelope: `u32 length, u8 version, u8 type, u16 flags, u32 epoch`, body.
//! Reading never allocates from a declared length alone.

use std::io::{ErrorKind, Read};

use miniz_oxide::{
    deflate::core::{
        CompressorOxide, TDEFLFlush, TDEFLStatus, compress, create_comp_flags_from_zip_params,
    },
    inflate::{
        TINFLStatus,
        core::{
            DecompressorOxide, decompress, inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
        },
    },
};

use crate::{
    Error, Result,
    bytes::Put,
    error::at_most,
    limits::{
        HEADER_BYTES, MAX_CONTROL_MESSAGE, MAX_DROP_MESSAGE, MAX_FRAME_MESSAGE, MAX_NOTES_MESSAGE,
        MAX_PATH_MESSAGE, MAX_SMALL_MESSAGE, MAX_TILE_MESSAGE, VERSION,
    },
};

const FLAG_DEFLATE: u16 = 1;
/// A deflated body starts with its inflated length.
const RAW_LENGTH_BYTES: usize = 4;
/// Deflate cannot shrink more than this, so a larger claim is a lie.
const MAX_DEFLATE_RATIO: usize = 1032;
/// Shorter bodies gain nothing from deflate.
const MIN_DEFLATE_BYTES: usize = 96;
/// On recorded frames level 6 makes an eighth less than level 1, for about
/// 0.1 ms more. Whole pictures take level 1: their time would show.
const DEFLATE_LEVEL: u8 = 6;
const FAST_DEFLATE_LEVEL: u8 = 1;
const FAST_FROM_BYTES: usize = 512 << 10;

/// The message types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MessageType {
    Tile = 1,
    Path = 2,
    Drop = 3,
    Frame = 4,
    Notes = 5,
    Control = 16,
    Ack = 17,
    Resync = 18,
}

impl MessageType {
    fn from_wire(value: u8) -> Result<Self> {
        Ok(match value {
            1 => Self::Tile,
            2 => Self::Path,
            3 => Self::Drop,
            4 => Self::Frame,
            5 => Self::Notes,
            16 => Self::Control,
            17 => Self::Ack,
            18 => Self::Resync,
            _ => {
                return Err(Error::Unknown {
                    what: "message type",
                    value: value.into(),
                });
            }
        })
    }

    /// The most bytes a body of this type has, before and after inflating.
    pub fn max_bytes(self) -> usize {
        match self {
            Self::Tile => MAX_TILE_MESSAGE,
            Self::Path => MAX_PATH_MESSAGE,
            Self::Drop => MAX_DROP_MESSAGE,
            Self::Frame => MAX_FRAME_MESSAGE,
            Self::Notes => MAX_NOTES_MESSAGE,
            Self::Control => MAX_CONTROL_MESSAGE,
            Self::Ack | Self::Resync => MAX_SMALL_MESSAGE,
        }
    }
}

/// One message with its body inflated, not yet understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawMessage {
    pub kind: MessageType,
    pub epoch: u32,
    pub body: Vec<u8>,
}

/// Reads one message; `None` when the stream ends between two messages.
///
/// Blocks: call it on a reader thread. After an error that is not
/// [fatal](Error::is_fatal) the stream stands at the next message.
pub fn read_message(stream: &mut impl Read) -> Result<Option<RawMessage>> {
    let mut length = [0; 4];
    if !read_or_end(stream, &mut length)? {
        return Ok(None);
    }
    let length = u32::from_le_bytes(length);
    let payload = usize::try_from(length)
        .ok()
        .and_then(|length| length.checked_sub(HEADER_BYTES))
        .filter(|payload| *payload <= MAX_TILE_MESSAGE)
        .ok_or(Error::Length(length))?;
    let mut header = [0; HEADER_BYTES];
    read_all(stream, &mut header)?;
    let [version, kind, flags_low, flags_high, epoch @ ..] = header;
    if version != VERSION {
        return Err(Error::Version(version));
    }
    let kind = match MessageType::from_wire(kind) {
        Ok(kind) if payload <= kind.max_bytes() => kind,
        refused => {
            skip(stream, payload)?;
            return Err(match refused {
                Ok(kind) => Error::limit("message bytes", payload, kind.max_bytes()),
                Err(error) => error,
            });
        }
    };
    // Grows with the bytes that arrive, not with the declared length.
    let mut body = Vec::new();
    stream.take(payload as u64).read_to_end(&mut body)?;
    if body.len() != payload {
        return Err(Error::Truncated);
    }
    let body = match u16::from_le_bytes([flags_low, flags_high]) {
        0 => body,
        FLAG_DEFLATE => inflate(&body, kind.max_bytes())?,
        flags => {
            return Err(Error::Unknown {
                what: "envelope flags",
                value: flags.into(),
            });
        }
    };
    Ok(Some(RawMessage {
        kind,
        epoch: u32::from_le_bytes(epoch),
        body,
    }))
}

/// Fills `buffer`, or returns false when the stream was already at its end.
fn read_or_end(stream: &mut impl Read, buffer: &mut [u8; 4]) -> Result<bool> {
    let mut filled = 0;
    while let Some(rest) = buffer.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        match stream.read(rest) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => return Err(Error::Truncated),
            Ok(count) => filled += count,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(true)
}

fn read_all(stream: &mut impl Read, buffer: &mut [u8]) -> Result<()> {
    stream.read_exact(buffer).map_err(|error| {
        if error.kind() == ErrorKind::UnexpectedEof {
            Error::Truncated
        } else {
            error.into()
        }
    })
}

fn skip(stream: &mut impl Read, count: usize) -> Result<()> {
    let count = count as u64;
    if std::io::copy(&mut stream.take(count), &mut std::io::sink())? != count {
        return Err(Error::Truncated);
    }
    Ok(())
}

fn inflate(body: &[u8], max: usize) -> Result<Vec<u8>> {
    let (length, data) = body
        .split_first_chunk::<RAW_LENGTH_BYTES>()
        .ok_or(Error::Deflate)?;
    let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|_| Error::Deflate)?;
    at_most("inflated bytes", length, max)?;
    if length > data.len().saturating_mul(MAX_DEFLATE_RATIO) {
        return Err(Error::Deflate);
    }
    let mut out = vec![0; length];
    let mut state = Box::new(DecompressorOxide::new());
    let (status, read, written) = decompress(
        &mut state,
        data,
        &mut out,
        0,
        TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
    );
    if status != TINFLStatus::Done || read != data.len() || written != length {
        return Err(Error::Deflate);
    }
    Ok(out)
}

/// Wraps bodies into envelopes and deflates what gets smaller by it.
pub(crate) struct Sealer {
    compressor: Box<CompressorOxide>,
    scratch: Vec<u8>,
}

impl Sealer {
    pub fn new() -> Self {
        // Window bits 0: no zlib header.
        let flags = create_comp_flags_from_zip_params(DEFLATE_LEVEL.into(), 0, 0);
        Self {
            compressor: Box::new(CompressorOxide::new(flags)),
            scratch: Vec::new(),
        }
    }

    /// Appends one message to `out`.
    pub fn seal(
        &mut self,
        kind: MessageType,
        epoch: u32,
        body: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<()> {
        at_most("message bytes", body.len(), kind.max_bytes())?;
        let deflated = self.deflate(body);
        let (flags, payload) = match deflated {
            Some(bytes) => (FLAG_DEFLATE, RAW_LENGTH_BYTES + bytes),
            None => (0, body.len()),
        };
        let length = |count: usize| {
            u32::try_from(count).map_err(|_| Error::limit("message bytes", count, MAX_TILE_MESSAGE))
        };
        out.put_u32(length(HEADER_BYTES + payload)?);
        out.put_u8(VERSION);
        out.put_u8(kind as u8);
        out.put_u16(flags);
        out.put_u32(epoch);
        match deflated.and_then(|bytes| self.scratch.get(..bytes)) {
            Some(bytes) => {
                out.put_u32(length(body.len())?);
                out.put(bytes);
            }
            None => out.put(body),
        }
        Ok(())
    }

    /// The bytes of `scratch` that hold the deflated body, if that is shorter.
    fn deflate(&mut self, body: &[u8]) -> Option<usize> {
        if body.len() < MIN_DEFLATE_BYTES {
            return None;
        }
        // No room for a longer result: the compressor stops and the body goes as it is.
        let room = body.len() - RAW_LENGTH_BYTES - 1;
        if self.scratch.len() < room {
            self.scratch.resize(room, 0);
        }
        self.compressor.reset();
        self.compressor
            .set_compression_level_raw(if body.len() < FAST_FROM_BYTES {
                DEFLATE_LEVEL
            } else {
                FAST_DEFLATE_LEVEL
            });
        let (status, read, written) = compress(
            &mut self.compressor,
            body,
            self.scratch.get_mut(..room)?,
            TDEFLFlush::Finish,
        );
        (status == TDEFLStatus::Done && read == body.len()).then_some(written)
    }
}

/// One message in its envelope.
pub(crate) fn seal(kind: MessageType, epoch: u32, body: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    Sealer::new().seal(kind, epoch, body, &mut out)?;
    Ok(out)
}
