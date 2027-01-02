//! Frames on a stream: four bytes of length, big-endian, and that much JSON.
//! The length is looked at before anything is read into memory, and memory
//! before anything is parsed.

use super::{Error, Result, SILENCE};
use serde::{Serialize, de::DeserializeOwned};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    time::{Instant, timeout, timeout_at},
};

/// Before the other side has proved who it is.
pub(super) const MAX_GREETING: usize = 4 * 1024;
/// From the hub: an answer, or the list of devices.
pub(super) const MAX_FROM_HUB: usize = 256 * 1024;
/// From a satellite: a snapshot with every place taken, or a long screen.
pub(super) const MAX_FROM_SATELLITE: usize = 4 * 1024 * 1024;
const HEAD: usize = 4;
/// Read at once at most. A frame grows as it arrives, not as it is announced.
const PIECE: usize = 64 * 1024;

const TOO_LONG: Error = Error::Protocol("a message is too long");
const ENDED: Error = Error::Gone;

/// The reading end. Dropping the future of [`Reading::next`] loses nothing.
pub(super) struct Reading<R> {
    stream: R,
    buffer: Vec<u8>,
    limit: usize,
    /// When the last byte came.
    heard: Instant,
}

impl<R: AsyncRead + Unpin> Reading<R> {
    /// `buffer` has what was already read of the stream.
    pub(super) fn new(stream: R, buffer: Vec<u8>, limit: usize) -> Self {
        Self {
            stream,
            buffer,
            limit,
            heard: Instant::now(),
        }
    }

    /// For the time after the greeting.
    pub(super) fn allow(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// The next message. An error is the end of the link: whatever follows a
    /// message that was not understood cannot be understood either.
    pub(super) async fn next<T: DeserializeOwned>(&mut self) -> Result<T> {
        loop {
            if let Some(length) = self.length()? {
                let end = HEAD + length;
                if self.buffer.len() >= end {
                    let message = serde_json::from_slice(&self.buffer[HEAD..end]);
                    self.buffer.drain(..end);
                    // The reason of the parser may quote the message.
                    return message.map_err(|_| Error::Protocol("a message cannot be read"));
                }
            }
            self.more().await?;
        }
    }

    fn length(&self) -> Result<Option<usize>> {
        let Some(head) = self.buffer.first_chunk::<HEAD>() else {
            return Ok(None);
        };
        let length = usize::try_from(u32::from_be_bytes(*head)).unwrap_or(usize::MAX);
        if length > self.limit {
            return Err(TOO_LONG);
        }
        Ok(Some(length))
    }

    async fn more(&mut self) -> Result<()> {
        self.buffer.reserve(PIECE);
        let read = self.stream.read_buf(&mut self.buffer);
        // What has already arrived is read even when this side was busy for
        // longer than the limit.
        match timeout_at(self.heard + SILENCE, read).await {
            Ok(Ok(0) | Err(_)) | Err(_) => Err(ENDED),
            Ok(Ok(_)) => {
                self.heard = Instant::now();
                Ok(())
            }
        }
    }
}

/// The writing end. A dropped [`Writing::send`] leaves half a frame behind, so
/// the link has to end with it.
pub(super) struct Writing<W> {
    stream: W,
    limit: usize,
}

impl<W: AsyncWrite + Unpin> Writing<W> {
    pub(super) fn new(stream: W, limit: usize) -> Self {
        Self { stream, limit }
    }

    /// Sends a message, or says that it is too long before a byte is sent.
    pub(super) async fn send(&mut self, message: &impl Serialize) -> Result<()> {
        let mut frame = vec![0; HEAD];
        serde_json::to_writer(&mut frame, message)
            .map_err(|_| Error::Protocol("a message cannot be written"))?;
        let length = frame.len() - HEAD;
        if length > self.limit {
            return Err(TOO_LONG);
        }
        let head = u32::try_from(length).map_err(|_| TOO_LONG)?;
        frame[..HEAD].copy_from_slice(&head.to_be_bytes());
        let send = async {
            self.stream.write_all(&frame).await?;
            self.stream.flush().await
        };
        match timeout(SILENCE, send).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(_) => Err(ENDED),
        }
    }

    /// Tells the other side that nothing more comes.
    pub(super) async fn close(mut self) {
        let _ = timeout(super::GREETING, self.stream.shutdown()).await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
