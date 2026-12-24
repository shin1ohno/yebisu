//! Framed mode: `[channel u32 LE][kind u8][length u32 LE][payload]`.

use crate::herdr::{Error, Result};
use tokio::io::{AsyncRead, AsyncReadExt as _};

const HEADER: usize = 9;

/// The kinds this program sends or reads.
pub(super) const DATA: u8 = 0;
pub(super) const CLOSE: u8 = 2;

pub(super) struct Frame {
    pub(super) channel: u32,
    pub(super) kind: u8,
    pub(super) payload: Vec<u8>,
}

pub(super) fn encode(channel: u32, kind: u8, payload: &[u8]) -> Result<Vec<u8>> {
    let length = u32::try_from(payload.len()).map_err(|_| Error::Response("too much to send"))?;
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(&channel.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Reads frames, each refused by its header when it is over `limit`.
pub(super) struct Frames<R> {
    source: R,
    buffer: Vec<u8>,
    limit: usize,
}

impl<R: AsyncRead + Unpin> Frames<R> {
    /// `read` is what already came from `source`.
    pub(super) fn new(source: R, read: Vec<u8>, limit: usize) -> Self {
        Self {
            source,
            buffer: read,
            limit,
        }
    }

    pub(super) fn source(&mut self) -> &mut R {
        &mut self.source
    }

    pub(super) async fn next(&mut self) -> Result<Frame> {
        loop {
            if let Some((header, rest)) = self.buffer.split_first_chunk::<HEADER>() {
                let [c0, c1, c2, c3, kind, l0, l1, l2, l3] = *header;
                let length = u32::from_le_bytes([l0, l1, l2, l3]) as usize;
                if length > self.limit {
                    return Err(Error::Response("a frame over the size limit"));
                }
                if rest.len() >= length {
                    let after = self.buffer.split_off(HEADER + length);
                    let mut payload = std::mem::replace(&mut self.buffer, after);
                    payload.drain(..HEADER);
                    return Ok(Frame {
                        channel: u32::from_le_bytes([c0, c1, c2, c3]),
                        kind,
                        payload,
                    });
                }
            }
            if self.source.read_buf(&mut self.buffer).await? == 0 {
                return Err(Error::Closed);
            }
        }
    }
}
