//! Newline-delimited messages with a size limit. [`Lines::next`] may be
//! dropped at any await without losing a byte, so it can wait in a `select!`.

use super::{Error, Result};
use tokio::io::{AsyncRead, AsyncReadExt as _};

pub(super) struct Lines<R> {
    source: R,
    buffer: Vec<u8>,
    /// Bytes of `buffer` already searched for a line end.
    searched: usize,
    limit: usize,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub(super) fn new(source: R, limit: usize) -> Self {
        Self {
            source,
            buffer: Vec::new(),
            searched: 0,
            limit,
        }
    }

    /// The next line without its end; `None` when the other side closed.
    pub(super) async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        loop {
            let unread = self.buffer.get(self.searched..).unwrap_or_default();
            if let Some(end) = unread.iter().position(|byte| *byte == b'\n') {
                let rest = self.buffer.split_off(self.searched + end + 1);
                let mut line = std::mem::replace(&mut self.buffer, rest);
                line.pop();
                self.searched = 0;
                return Ok(Some(line));
            }
            self.searched = self.buffer.len();
            if self.buffer.len() > self.limit {
                return Err(Error::Response("a line over the size limit"));
            }
            if self.source.read_buf(&mut self.buffer).await? == 0 {
                return Ok(None);
            }
        }
    }

    /// The source, and what was read past the last line.
    pub(super) fn into_parts(self) -> (R, Vec<u8>) {
        (self.source, self.buffer)
    }
}
