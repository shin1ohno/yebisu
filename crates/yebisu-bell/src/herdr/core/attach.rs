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

    /// Types `text` as it is. With `paste` it is marked as one paste when the
    /// program asked for that, so its line ends are not taken for Enter; it has
    /// no escape character, so it cannot end the paste itself.
    pub async fn write(
        &self,
        terminal: &str,
        (cols, rows): (u16, u16),
        text: &str,
        paste: bool,
    ) -> Result<()> {
        let params = json!({"terminal": terminal, "cols": cols, "rows": rows});
        let typing = async {
            let mut attachment = self.attach(params).await?;
            let marked =
                paste && rfind(&attachment.paint, PASTE_ON) > rfind(&attachment.paint, PASTE_OFF);
            let typed = if marked {
                format!("\x1b[200~{text}\x1b[201~").into_bytes()
            } else {
                text.as_bytes().to_vec()
            };
            let channel = attachment.channel;
            let mut out = frame::encode(channel, DATA, &typed)?;
            out.extend(frame::encode(channel, CLOSE, &[])?);
            attachment.frames.source().write_all(&out).await?;
            // The core answers a detach after everything before it.
            loop {
                let frame = attachment.frames.next().await?;
                if frame.channel == channel && frame.kind == CLOSE {
                    return Ok(());
                }
            }
        };
        tokio::time::timeout(TIMEOUT, typing)
            .await
            .map_err(|_| Error::Timeout)?
    }
}

fn find(bytes: &[u8], part: &[u8]) -> Option<usize> {
    bytes.windows(part.len()).position(|window| window == part)
}

fn rfind(bytes: &[u8], part: &[u8]) -> Option<usize> {
    bytes.windows(part.len()).rposition(|window| window == part)
}
