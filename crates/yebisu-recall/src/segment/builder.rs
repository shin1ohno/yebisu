//! Building a segment, on the host.

use super::{Head, KeyPoint, MAGIC, MAX_BODY, MAX_HEAD, MAX_KEYS, VERSION, fits, is_keyframe};
use crate::{
    Error, Result,
    codec::Writer,
    event_code::Cursor,
    model::{Event, HostId, Moment, TerminalUid},
};
use std::fmt;
use zstd::{bulk::Compressor, zstd_safe::CParameter};

/// The zstd level to use for [`Builder::finish`]. On captures of vim, less, top,
/// tmux, git and a redrawing agent it packs 120 to 620 MB/s. Level 3 gives files
/// 8 to 27% larger; level 9 takes 1.3 to 2.3 times as long for 3 to 7% less.
pub const LEVEL: i32 = 6;
/// zstd's window, 2^23 bytes: a whole segment, so that a redraw finds the same
/// screen however long ago it was drawn. The reader needs memory for the whole
/// segment anyway. Long distance matching stays off: at this level it made the
/// files larger and took longer.
const WINDOW: u32 = 23;
/// The body grows by this much at a time. Doubling would leave up to 8 MiB
/// unused for each terminal.
const GROWTH: usize = 256 << 10;

/// The segment that is being recorded.
pub struct Builder {
    head: Head,
    body: Vec<u8>,
}

/// The head alone: terminal content never reaches a log.
impl fmt::Debug for Builder {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.head, out)
    }
}

impl Builder {
    /// `first` is where the terminal's last segment ended, or the moment
    /// recording starts with number 0; `previous` is that segment's digest.
    pub fn new(
        uid: TerminalUid,
        host: HostId,
        index: u32,
        first: Cursor,
        previous: Option<[u8; 32]>,
        rules: impl Into<String>,
    ) -> Self {
        Self {
            head: Head {
                uid,
                host,
                index,
                first,
                last: first,
                previous,
                rules: rules.into(),
                raw_bytes: 0,
                masked: 0,
                keys: Vec::new(),
            },
            body: Vec::new(),
        }
    }

    /// Adds an event and returns its number. The first three must be a
    /// `Record`, a `Size` and a keyframe. After an error nothing has changed.
    pub fn push(&mut self, at: Moment, event: &Event) -> Result<u64> {
        if !fits(self.head.last.seq - self.head.first.seq, event) {
            return Err(Error::Invalid("segment start"));
        }
        let key = is_keyframe(event);
        if key && self.head.keys.len() == MAX_KEYS {
            return Err(super::too_many_keys(MAX_KEYS + 1));
        }
        let content = match event {
            Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.len(),
            _ => 0,
        };
        let offset = self.body.len();
        let needed = content + 64;
        if self.body.capacity() - offset < needed {
            self.body.reserve_exact(needed.max(GROWTH));
        }
        let mut cursor = self.head.last;
        let seq = cursor.write(at, event, &mut self.body)?;
        if self.body.len() > MAX_BODY {
            let got = self.body.len() as u64;
            self.body.truncate(offset);
            return Err(Error::TooLarge {
                what: "segment body",
                got,
                limit: MAX_BODY as u64,
            });
        }
        self.head.last = cursor;
        if key {
            self.head.keys.push(KeyPoint {
                offset: offset as u64,
                at: cursor.at,
                seq,
            });
        } else {
            self.head.raw_bytes += content as u64;
        }
        Ok(seq)
    }

    /// [`Self::push`] for a keyframe, and for nothing else.
    pub fn push_key(&mut self, at: Moment, event: &Event) -> Result<u64> {
        if is_keyframe(event) {
            self.push(at, event)
        } else {
            Err(Error::Invalid("keyframe"))
        }
    }

    /// Counts values the masking rules overwrote.
    pub fn note_masked(&mut self, values: u64) {
        self.head.masked = self.head.masked.saturating_add(values);
    }

    /// Bytes of the body so far, which this holds in memory.
    pub fn len(&self) -> usize {
        self.body.len()
    }

    pub fn is_empty(&self) -> bool {
        self.body.is_empty()
    }

    /// Bytes the terminal sent so far, without keyframes: what the limit of
    /// 8 MiB and the distance between keyframes count.
    pub fn raw_bytes(&self) -> u64 {
        self.head.raw_bytes
    }

    /// The position after the last entry: `first` of the next segment.
    pub fn cursor(&self) -> Cursor {
        self.head.last
    }

    /// The segment file. The builder keeps its content, so a file that could
    /// not be stored can be made again, and an unfinished segment can be shown.
    pub fn finish(&self, level: i32) -> Result<Vec<u8>> {
        self.head.check()?;
        let head = serde_json::to_vec(&self.head).map_err(|_| Error::Invalid("segment head"))?;
        if head.len() > MAX_HEAD {
            return Err(Error::TooLarge {
                what: "segment head",
                got: head.len() as u64,
                limit: MAX_HEAD as u64,
            });
        }
        // One call for the whole body, so the frame declares its size, which the
        // reader holds it to.
        let mut compressor = Compressor::new(level)?;
        compressor.set_parameter(CParameter::WindowLog(WINDOW))?;
        let frame = compressor.compress(&self.body)?;
        let mut out = Vec::with_capacity(MAGIC.len() + 8 + head.len() + frame.len());
        out.extend_from_slice(&MAGIC);
        out.number(u64::from(VERSION));
        out.bytes(&head);
        out.extend_from_slice(&frame);
        Ok(out)
    }
}
