//! A terminal's screen with its colors, and typing into it. Both go through
//! `terminal.attach`, the only call that offers either.
//!
//! An observer types and resizes nothing. A typing attach names the size the
//! terminal already has, so the grid stays as the desktop set it.

use super::{
    frame::{self, CLOSE, DATA, Frames},
    link::{GENERATION, Link, answer, request},
};
use crate::herdr::{Error, Result, lines::Lines};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{io::AsyncWriteExt as _, net::UnixStream};

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HELLO: usize = 64 * 1024;
/// A frame with one screen; larger ones are not a screen for a phone.
const MAX_FRAME: usize = 4 * 1024 * 1024;
/// The first paint ends with the state of this private mode of herdr-core.
/// Reports and live output follow it.
const PAINTED: &[u8] = b"\x1b[?9001";
const PASTE_ON: &[u8] = b"\x1b[?2004h";
const PASTE_OFF: &[u8] = b"\x1b[?2004l";
const APPLICATION_ON: &[u8] = b"\x1b[?1h";
const APPLICATION_OFF: &[u8] = b"\x1b[?1l";
const KITTY: &[u8] = b"\x1b[=";
const OTHER_KEYS: &[u8] = b"\x1b[>4;2m";

#[derive(Deserialize)]
struct Attached {
    channel: u32,
}

struct Attachment {
    frames: Frames<UnixStream>,
    channel: u32,
    paint: Vec<u8>,
}

impl Link<'_> {
    async fn attach(&self, params: Value) -> Result<Attachment> {
        let mut stream = self.connect().await?;
        let hello = json!({"framed": true, "generation": GENERATION});
        stream.write_all(&request("hello", &hello)).await?;
        let mut lines = Lines::new(stream, MAX_HELLO);
        let hello: Value = answer(&lines.next().await?.ok_or(Error::Closed)?)?;
        if hello["framed"] != true {
            return Err(Error::Unsupported);
        }
        let (stream, read) = lines.into_parts();
        let mut frames = Frames::new(stream, read, MAX_FRAME);
        let mut call = request("terminal.attach", &params);
        call.pop();
        let call = frame::encode(0, DATA, &call)?;
        frames.source().write_all(&call).await?;
        let channel = loop {
            let frame = frames.next().await?;
            if frame.channel == 0 && frame.kind == DATA {
                break answer::<Attached>(&frame.payload)?.channel;
            }
        };
        let mut paint = Vec::new();
        while find(&paint, PAINTED).is_none() {
            let frame = frames.next().await?;
            match (frame.channel == channel, frame.kind) {
                (true, DATA) => paint.extend_from_slice(&frame.payload),
                (true, CLOSE) => return Err(Error::Closed),
                _ => {}
            }
            if paint.len() > MAX_FRAME {
                return Err(Error::Response("a screen over the size limit"));
            }
        }
        Ok(Attachment {
            frames,
            channel,
            paint,
        })
    }

    /// The screen of `terminal` now, as text with SGR sequences between other
    /// sequences, one screen row per line.
    pub async fn screen(&self, terminal: &str, cols: u16, rows: u16) -> Result<String> {
        let params = json!({"terminal": terminal, "cols": cols, "rows": rows, "observe": true});
        let attachment = tokio::time::timeout(TIMEOUT, self.attach(params))
            .await
            .map_err(|_| Error::Timeout)??;
        let end = find(&attachment.paint, PAINTED).unwrap_or(attachment.paint.len());
        let screen = attachment.paint.get(..end).unwrap_or_default();
        Ok(String::from_utf8_lossy(screen).into_owned())
    }

    /// Opens a stream that types into `terminal`.
    pub async fn typist(&self, terminal: &str, (cols, rows): (u16, u16)) -> Result<Typist> {
        let params = json!({"terminal": terminal, "cols": cols, "rows": rows});
        let attachment = tokio::time::timeout(TIMEOUT, self.attach(params))
            .await
            .map_err(|_| Error::Timeout)??;
        Ok(Typist(attachment))
    }
}

/// A stream that types into one terminal. The core passes its bytes on at
/// once, while it holds named keys back for three seconds after any typing, so
/// that nothing checked before is still certain when they arrive.
pub struct Typist(Attachment);

/// What the program asked keys to look like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// Cursor keys in application mode.
    pub application: bool,
    /// The flags of the kitty keyboard protocol.
    pub kitty: u8,
    /// Keys with modifiers in the form of xterm's `modifyOtherKeys` 2.
    pub other_keys: bool,
}

impl Typist {
    pub fn modes(&self) -> Modes {
        Modes::of(&self.0.paint)
    }

    /// Types `text` as one paste when the program asked for that, so its line
    /// ends are not taken for Enter. It has no escape character, so it cannot
    /// end the paste itself.
    pub async fn paste(&mut self, text: &str) -> Result<()> {
        if rfind(&self.0.paint, PASTE_ON) > rfind(&self.0.paint, PASTE_OFF) {
            self.send(format!("\x1b[200~{text}\x1b[201~").as_bytes())
                .await
        } else {
            self.send(text.as_bytes()).await
        }
    }

    pub async fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.write(DATA, bytes).await
    }

    /// Returns once the core has taken everything.
    pub async fn close(mut self) -> Result<()> {
        self.write(CLOSE, &[]).await?;
        let channel = self.0.channel;
        let closed = async {
            loop {
                let frame = self.0.frames.next().await?;
                if frame.channel == channel && frame.kind == CLOSE {
                    return Ok(());
                }
            }
        };
        tokio::time::timeout(TIMEOUT, closed)
            .await
            .map_err(|_| Error::Timeout)?
    }

    async fn write(&mut self, kind: u8, bytes: &[u8]) -> Result<()> {
        let frame = frame::encode(self.0.channel, kind, bytes)?;
        let written = self.0.frames.source().write_all(&frame);
        tokio::time::timeout(TIMEOUT, written)
            .await
            .map_err(|_| Error::Timeout)??;
        Ok(())
    }
}

impl Modes {
    /// The paint sets every mode: first all to nothing, then the ones in use.
    fn of(paint: &[u8]) -> Self {
        let kitty = rfind(paint, KITTY).and_then(|at| {
            let digits = paint.get(at + KITTY.len()..)?;
            let end = digits.iter().position(|byte| *byte == b';')?;
            std::str::from_utf8(digits.get(..end)?).ok()?.parse().ok()
        });
        Self {
            application: rfind(paint, APPLICATION_ON) > rfind(paint, APPLICATION_OFF),
            kitty: kitty.unwrap_or_default(),
            other_keys: rfind(paint, OTHER_KEYS).is_some(),
        }
    }
}

fn find(bytes: &[u8], part: &[u8]) -> Option<usize> {
    bytes.windows(part.len()).position(|window| window == part)
}

fn rfind(bytes: &[u8], part: &[u8]) -> Option<usize> {
    bytes.windows(part.len()).rposition(|window| window == part)
}
