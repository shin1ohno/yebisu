//! Framed mode: `[channel u32 LE][kind u8][length u32 LE][payload]`. Channel 0
//! carries JSON-RPC; every attached terminal and the event stream have their own.

use crate::{Error, Result};
use std::io::{self, Read};

pub const HEADER: usize = 9;
/// The core refuses to build a larger frame, so a larger length is not one.
pub const MAX_PAYLOAD: usize = 16 << 20;
/// What one read from the socket may bring.
const READ: usize = 256 << 10;

pub const DATA: u8 = 0;
/// The receiver consumed this many bytes (u32 LE); the sender may send more.
pub const CREDIT: u8 = 1;
/// The channel is over; from the core with a reason in JSON.
pub const CLOSE: u8 = 2;
/// Core to viewer, on cores that offer `size_control`: u16 cols, u16 rows, u8 flags,
/// in order with the output around it.
pub const SIZE_CONTROL: u8 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    pub channel: u32,
    pub kind: u8,
    pub payload: &'a [u8],
}

pub fn encode(channel: u32, kind: u8, payload: &[u8]) -> Result<Vec<u8>> {
    let len = u32::try_from(payload.len())
        .ok()
        .filter(|_| payload.len() <= MAX_PAYLOAD)
        .ok_or(Error::Protocol("frame length"))?;
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(&channel.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Cuts what arrives on a socket into lines first and frames afterwards.
#[derive(Debug, Default)]
pub struct Splitter {
    buffer: Vec<u8>,
    /// Bytes of `buffer` already handed out.
    taken: usize,
    /// Bytes of `buffer` that came from the socket.
    filled: usize,
}

impl Splitter {
    /// Reads once. `Ok(0)` is the end of the connection.
    pub fn fill(&mut self, from: &mut impl Read) -> io::Result<usize> {
        self.buffer.copy_within(self.taken..self.filled, 0);
        self.filled -= self.taken;
        self.taken = 0;
        let wanted = self.filled + self.pending().map_or(READ, |rest| rest.max(READ));
        if self.buffer.len() < wanted || self.buffer.len() > 4 * wanted {
            self.buffer.resize(wanted, 0);
            self.buffer.shrink_to(wanted);
        }
        loop {
            match from.read(&mut self.buffer[self.filled..]) {
                Ok(read) => {
                    self.filled += read;
                    return Ok(read);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn rest(&self) -> &[u8] {
        &self.buffer[self.taken..self.filled]
    }

    /// How many bytes the frame at the front still lacks.
    fn pending(&self) -> Option<usize> {
        let (_, len) = header(self.rest())?;
        (len <= MAX_PAYLOAD)
            .then(|| (HEADER + len).saturating_sub(self.rest().len()))
            .filter(|rest| *rest > 0)
    }

    /// A line of the plain mode every connection starts in, without its end.
    pub fn line(&mut self, limit: usize) -> Result<Option<Vec<u8>>> {
        let rest = self.rest();
        let Some(end) = rest.iter().position(|byte| *byte == b'\n') else {
            return if rest.len() > limit {
                Err(Error::Protocol("line length"))
            } else {
                Ok(None)
            };
        };
        let line = rest[..end].to_vec();
        self.taken += end + 1;
        Ok(Some(line))
    }

    pub fn frame(&mut self) -> Result<Option<Frame<'_>>> {
        let Some(((channel, kind), len)) = header(self.rest()) else {
            return Ok(None);
        };
        if len > MAX_PAYLOAD {
            return Err(Error::Protocol("frame length"));
        }
        let start = self.taken + HEADER;
        let end = start + len;
        if end > self.filled {
            return Ok(None);
        }
        self.taken = end;
        Ok(Some(Frame {
            channel,
            kind,
            payload: &self.buffer[start..end],
        }))
    }
}

fn header(bytes: &[u8]) -> Option<((u32, u8), usize)> {
    let (head, _) = bytes.split_first_chunk::<HEADER>()?;
    let [c0, c1, c2, c3, kind, l0, l1, l2, l3] = *head;
    let len = usize::try_from(u32::from_le_bytes([l0, l1, l2, l3])).ok()?;
    Some(((u32::from_le_bytes([c0, c1, c2, c3]), kind), len))
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
