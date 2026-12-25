//! Framed mode of protocol generation 1: a channel (u32), a kind (u8) and a
//! length (u32), little-endian, and then the payload.
use crate::{Error, Result};

/// The bytes before each payload.
const HEADER: usize = 9;
/// The largest payload either side may send.
pub(super) const MAX_PAYLOAD: usize = 16 << 20;

/// What a frame carries. The numbers are the protocol's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A JSON-RPC message on channel 0, stream bytes on any other.
    Data = 0,
    /// How many bytes the receiver has read.
    Credit = 1,
    /// The channel is over.
    Close = 2,
    /// The viewer's columns and rows.
    Resize = 3,
    /// Whether the viewer has the focus.
    Focus = 4,
    /// How the viewer looks.
    Facts = 5,
}

impl Kind {
    fn read(byte: u8) -> Result<Self> {
        Ok(match byte {
            0 => Self::Data,
            1 => Self::Credit,
            2 => Self::Close,
            3 => Self::Resize,
            4 => Self::Focus,
            5 => Self::Facts,
            _ => return Err(Error::Invalid("frame")),
        })
    }
}

/// One whole frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Frame {
    pub(super) channel: u32,
    pub(super) kind: Kind,
    pub(super) payload: Vec<u8>,
}

/// Appends a frame to `out`.
pub(super) fn encode(
    channel: u32,
    kind: Kind,
    payload: &[u8],
    out: &mut impl Extend<u8>,
) -> Result<()> {
    let len = u32::try_from(payload.len()).ok();
    let len = len.filter(|_| payload.len() <= MAX_PAYLOAD);
    let len = len.ok_or(Error::TooLarge {
        what: "frame",
        limit: MAX_PAYLOAD,
    })?;
    out.extend(channel.to_le_bytes());
    out.extend([kind as u8]);
    out.extend(len.to_le_bytes());
    out.extend(payload.iter().copied());
    Ok(())
}

/// Collects bytes until they make whole frames.
#[derive(Clone, Debug, Default)]
pub(super) struct Decoder {
    bytes: Vec<u8>,
    start: usize,
}

impl Decoder {
    pub(super) fn push(&mut self, bytes: &[u8]) {
        if self.start * 2 >= self.bytes.len() {
            self.bytes.drain(..self.start);
            self.start = 0;
        }
        self.bytes.extend_from_slice(bytes);
    }

    /// The next whole frame. A header that cannot be right is an error before
    /// its payload is waited for.
    pub(super) fn next_frame(&mut self) -> Result<Option<Frame>> {
        let ready = &self.bytes[self.start..];
        let Some((&[a, b, c, d, kind, e, f, g, h], rest)) = ready.split_first_chunk::<HEADER>()
        else {
            return Ok(None);
        };
        let kind = Kind::read(kind)?;
        let len = usize::try_from(u32::from_le_bytes([e, f, g, h]))
            .ok()
            .filter(|len| *len <= MAX_PAYLOAD)
            .ok_or(Error::Invalid("frame"))?;
        let Some(payload) = rest.get(..len) else {
            return Ok(None);
        };
        let frame = Frame {
            channel: u32::from_le_bytes([a, b, c, d]),
            kind,
            payload: payload.to_vec(),
        };
        self.start += HEADER + len;
        Ok(Some(frame))
    }
}
