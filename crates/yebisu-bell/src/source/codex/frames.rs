//! WebSocket messages (RFC 6455) over the app server's Unix socket: the few
//! parts a client needs. It offers no extension, so the server uses none.
//!
//! A message that is too large is read past and reported as such. Closing the
//! connection for it would only bring the same message again after the next one.

use super::{Error, Result};
use crate::random;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{path::Path, time::Duration};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, sink},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::timeout,
};
use yebisu_bell_core::agent::MAX_PAYLOAD;

/// For connecting, for the reply to the handshake, and for one message to
/// leave. All of it stays on this machine.
const TIMEOUT: Duration = Duration::from_secs(2);
/// Bytes of the reply to the handshake.
const MAX_HEAD: u64 = 8 * 1024;
const MAX_CONTROL: u64 = 125;

const CONTINUATION: u8 = 0x0;
const TEXT: u8 = 0x1;
const BINARY: u8 = 0x2;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xA;

const LAST: u8 = 0x80;
const RESERVED: u8 = 0x70;
const MASKED: u8 = 0x80;

/// What the server sent.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Frame {
    Message(Vec<u8>),
    /// A message that was read past.
    TooLarge,
    /// To be returned with [`Writer::pong`].
    Ping(Vec<u8>),
}

#[derive(Debug)]
pub(super) struct Reader {
    stream: BufReader<OwnedReadHalf>,
    /// The parts of a message whose end is still to come.
    partial: Option<Partial>,
}

#[derive(Debug, Default)]
struct Partial {
    bytes: Vec<u8>,
    too_large: bool,
}

#[derive(Debug)]
pub(super) struct Writer(OwnedWriteHalf);

/// Connects to `socket`, which must belong to this user: whoever answers there
/// is shown to the owner as an agent.
pub(super) async fn connect(socket: &Path) -> Result<(Reader, Writer)> {
    connect_within(socket, TIMEOUT).await
}

async fn connect_within(socket: &Path, limit: Duration) -> Result<(Reader, Writer)> {
    let stream = timeout(limit, UnixStream::connect(socket))
        .await
        .map_err(|_| Error::Timeout)??;
    if stream.peer_cred()?.uid() != rustix::process::getuid().as_raw() {
        return Err(Error::Foreign);
    }
    timeout(limit, handshake(stream))
        .await
        .map_err(|_| Error::Timeout)?
}

async fn handshake(stream: UnixStream) -> Result<(Reader, Writer)> {
    let (read, mut write) = stream.into_split();
    let key = STANDARD.encode(random_bytes::<16>()?);
    let request = format!(
        "GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n\r\n"
    );
    write.write_all(request.as_bytes()).await?;
    let mut read = BufReader::new(read);
    let mut head = (&mut read).take(MAX_HEAD);
    let mut line = Vec::new();
    head.read_until(b'\n', &mut line).await?;
    // Its proof of having read the key protects against caches in between.
    // There is none on this socket, and its owner has been checked.
    let mut words = line.split(|byte| *byte == b' ');
    if !words.next().is_some_and(|word| word.starts_with(b"HTTP/")) || words.next() != Some(b"101")
    {
        return Err(Error::Protocol("no WebSocket"));
    }
    loop {
        line.clear();
        head.read_until(b'\n', &mut line).await?;
        match line.as_slice() {
            b"\r\n" | b"\n" => break,
            line if line.ends_with(b"\n") => {}
            _ => return Err(Error::Protocol("no end of its headers")),
        }
    }
    let reader = Reader {
        stream: read,
        partial: None,
    };
    Ok((reader, Writer(write)))
}

struct Head {
    last: bool,
    code: u8,
    length: u64,
}

impl Reader {
    /// The next message. Dropping the future loses the place in the stream, so
    /// one task reads and does nothing else.
    pub(super) async fn next(&mut self) -> Result<Frame> {
        loop {
            let head = self.head().await?;
            match head.code {
                TEXT | BINARY | CONTINUATION => {
                    if (head.code == CONTINUATION) != self.partial.is_some() {
                        return Err(Error::Protocol("parts of messages out of order"));
                    }
                    let mut partial = self.partial.take().unwrap_or_default();
                    self.part(&mut partial, head.length).await?;
                    if !head.last {
                        self.partial = Some(partial);
                    } else if partial.too_large {
                        return Ok(Frame::TooLarge);
                    } else {
                        return Ok(Frame::Message(partial.bytes));
                    }
                }
                PING | PONG if head.last && head.length <= MAX_CONTROL => {
                    let mut control = Partial::default();
                    self.part(&mut control, head.length).await?;
                    if head.code == PING {
                        return Ok(Frame::Ping(control.bytes));
                    }
                }
                CLOSE => return Err(Error::Closed),
                _ => return Err(Error::Protocol("an unknown frame")),
            }
        }
    }

    async fn head(&mut self) -> Result<Head> {
        let [first, second] = self.array().await?;
        if first & RESERVED != 0 || second & MASKED != 0 {
            return Err(Error::Protocol("a frame of an extension"));
        }
        let length = match second {
            126 => u16::from_be_bytes(self.array().await?).into(),
            127 => u64::from_be_bytes(self.array().await?),
            short => short.into(),
        };
        Ok(Head {
            last: first & LAST != 0,
            code: first & 0x0F,
            length,
        })
    }

    async fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.stream.read_exact(&mut bytes).await.map_err(ended)?;
        Ok(bytes)
    }

    /// Reads a part of a message, or past it once there is too much of it.
    async fn part(&mut self, partial: &mut Partial, length: u64) -> Result<()> {
        let room = MAX_PAYLOAD.saturating_sub(partial.bytes.len()) as u64;
        let mut rest = (&mut self.stream).take(length);
        let read = if partial.too_large || length > room {
            partial.too_large = true;
            partial.bytes = Vec::new();
            tokio::io::copy(&mut rest, &mut sink()).await?
        } else {
            // Grows with what arrives, not with what the header promises.
            rest.read_to_end(&mut partial.bytes).await? as u64
        };
        if read < length {
            return Err(Error::Closed);
        }
        Ok(())
    }
}

impl Writer {
    pub(super) async fn message(&mut self, text: &[u8]) -> Result<()> {
        self.frame(TEXT, text).await
    }

    pub(super) async fn pong(&mut self, payload: &[u8]) -> Result<()> {
        self.frame(PONG, payload).await
    }

    /// After an error the server may have a part of the frame, so nothing else
    /// may be written.
    async fn frame(&mut self, code: u8, payload: &[u8]) -> Result<()> {
        let mask = random_bytes::<4>()?;
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(LAST | code);
        match payload.len() {
            length @ ..126 => frame.push(MASKED | u8::try_from(length).unwrap_or_default()),
            length => match u16::try_from(length) {
                Ok(length) => {
                    frame.push(MASKED | 126);
                    frame.extend(length.to_be_bytes());
                }
                Err(_) => {
                    frame.push(MASKED | 127);
                    frame.extend((length as u64).to_be_bytes());
                }
            },
        }
        frame.extend(mask);
        let masked = payload.iter().zip(mask.iter().cycle());
        frame.extend(masked.map(|(byte, mask)| byte ^ mask));
        timeout(TIMEOUT, self.0.write_all(&frame))
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(ended)
    }
}

fn ended(error: std::io::Error) -> Error {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe | ErrorKind::ConnectionReset => {
            Error::Closed
        }
        _ => Error::Io(error),
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    random::bytes().map_err(|_| Error::Io(std::io::Error::other("no random bytes")))
}

#[cfg(test)]
#[path = "frames_tests.rs"]
mod tests;
