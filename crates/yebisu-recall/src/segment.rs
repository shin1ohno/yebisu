//! A stretch of one terminal as a file that replays on its own.
//!
//! ```text
//! "YRSG", version, head length (both LEB128), head as JSON, one zstd frame
//! ```
//!
//! The frame holds entries (`event_code`): a `Record`, a `Size`, a keyframe,
//! then what happened, with more keyframes in between. The head is readable
//! without unpacking the frame. A segment may come from anybody: reading one
//! checks every entry's bounds, every key and the head's numbers before any of
//! them is used.

mod blocks;
#[cfg(feature = "write")]
mod builder;
pub(crate) mod inflate;

#[cfg(feature = "write")]
pub use builder::{Builder, LEVEL};

use crate::{
    Error, Result,
    codec::Reader,
    event_code::{Cursor, Decoded, Skipped},
    model::{Event, HostId, MAX_TEXT, Moment, PaintReason, TerminalUid},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

const MAGIC: [u8; 4] = *b"YRSG";
const VERSION: u32 = 1;
/// Bytes of the head as JSON.
const MAX_HEAD: usize = 1 << 20;
/// Bytes of the unpacked body. A segment ends at 8 MiB of output, but one paint
/// with its history and the keyframes come on top.
pub const MAX_BODY: usize = 64 << 20;
/// Keyframes of one segment.
pub const MAX_KEYS: usize = 4096;

/// A keyframe: replay can start here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPoint {
    /// Where the entry starts in the unpacked body.
    pub offset: u64,
    /// The entry's own moment and number.
    pub at: Moment,
    pub seq: u64,
}

/// What a segment says about itself. Fields may be added, with a default.
///
/// From [`read_head`] this is a claim, consistent in itself and no more. Only
/// [`Segment::decode`] holds the positions, the keys and `raw_bytes` against the
/// entries. Nothing can check `masked`, `host`, `uid` and `rules`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub uid: TerminalUid,
    pub host: HostId,
    /// The segment's number within its terminal, from 0.
    pub index: u32,
    /// The position before the first entry.
    #[serde(with = "CursorForm")]
    pub first: Cursor,
    /// The position after the last entry: where the next segment starts.
    #[serde(with = "CursorForm")]
    pub last: Cursor,
    /// [`digest`] of the segment before this one; `None` for the first.
    #[serde(default, with = "digest_text")]
    pub previous: Option<[u8; 32]>,
    /// The names of the masking rules that were in force.
    pub rules: String,
    /// Bytes the terminal sent: output and paints, without our own keyframes.
    pub raw_bytes: u64,
    /// Values that were overwritten by the masking rules.
    pub masked: u64,
    /// Every keyframe; the first is the segment's third entry.
    pub keys: Vec<KeyPoint>,
}

/// [`Cursor`] as JSON.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Cursor")]
struct CursorForm {
    at: Moment,
    seq: u64,
}

/// A digest as 64 hexadecimal digits.
mod digest_text {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    use std::fmt::Write;

    pub fn serialize<S: Serializer>(value: &Option<[u8; 32]>, to: S) -> Result<S::Ok, S::Error> {
        match value {
            None => to.serialize_none(),
            Some(digest) => {
                let mut text = String::with_capacity(64);
                for byte in digest {
                    write!(text, "{byte:02x}").map_err(serde::ser::Error::custom)?;
                }
                to.serialize_some(&text)
            }
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<[u8; 32]>, D::Error> {
        let Some(text) = Option::<String>::deserialize(from)? else {
            return Ok(None);
        };
        let mut digest = [0; 32];
        if text.len() != 64 || !text.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Err(D::Error::custom("not a digest"));
        }
        for (byte, at) in digest.iter_mut().zip((0..64).step_by(2)) {
            *byte = u8::from_str_radix(&text[at..at + 2], 16).map_err(D::Error::custom)?;
        }
        Ok(Some(digest))
    }
}

/// SHA-256 of a segment file as built, before it is sealed. The next segment
/// carries it, so a lost or replaced file shows on every device.
pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Reads the head alone and returns it with the offset of the body. `bytes`
/// may stop anywhere after the head. What the head says of the body is not
/// checked: a wrong one can claim that nothing happened.
pub fn read_head(bytes: &[u8]) -> Result<(Head, usize)> {
    let mut from = Reader::new(bytes);
    if from.array("segment mark")? != MAGIC {
        return Err(Error::Invalid("segment mark"));
    }
    let version = from.number("segment version")?;
    if version != u64::from(VERSION) {
        return Err(Error::Version {
            what: "segment",
            version: u32::try_from(version).unwrap_or(u32::MAX),
        });
    }
    let head = from.bytes(MAX_HEAD, "segment head")?;
    let head: Head = serde_json::from_slice(head).map_err(|_| Error::Invalid("segment head"))?;
    head.check()?;
    Ok((head, bytes.len() - from.remaining()))
}

impl Head {
    /// Everything that can be wrong without looking at the body.
    fn check(&self) -> Result<()> {
        if self.keys.len() > MAX_KEYS {
            return Err(too_many_keys(self.keys.len()));
        }
        let first = self
            .keys
            .first()
            .ok_or(Error::Invalid("segment without a keyframe"))?;
        let last = self.keys.last().unwrap_or(first);
        let ordered = self
            .keys
            .is_sorted_by(|a, b| a.offset < b.offset && a.seq < b.seq && a.at <= b.at);
        if !ordered
            || Some(first.seq) != self.first.seq.checked_add(2)
            || first.at < self.first.at
            || last.at > self.last.at
            || last.seq >= self.last.seq
        {
            return Err(Error::Invalid("segment keys"));
        }
        if self.rules.len() > MAX_TEXT {
            return Err(Error::TooLarge {
                what: "mask rules",
                got: self.rules.len() as u64,
                limit: MAX_TEXT as u64,
            });
        }
        Ok(())
    }
}

fn too_many_keys(got: usize) -> Error {
    Error::TooLarge {
        what: "segment keys",
        got: got as u64,
        limit: MAX_KEYS as u64,
    }
}

fn is_keyframe(event: &Event) -> bool {
    matches!(
        event,
        Event::Paint {
            reason: PaintReason::Keyframe,
            ..
        }
    )
}

/// Whether `event` may be the entry number `place` of a segment.
fn fits(place: u64, event: &Event) -> bool {
    match place {
        0 => matches!(event, Event::Record(_)),
        1 => matches!(event, Event::Size { .. }),
        2 => is_keyframe(event),
        _ => true,
    }
}

/// A segment, unpacked and checked: every entry starts and ends where it
/// should, their count, moments and bytes are the head's, and its keys are the
/// keyframes, all of them.
#[derive(Clone)]
pub struct Segment {
    head: Head,
    body: Vec<u8>,
    /// The position before each key's entry.
    starts: Vec<Cursor>,
}

impl Segment {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (head, body) = read_head(bytes)?;
        let body = inflate::inflate(&bytes[body..], MAX_BODY)?;
        let starts = check_body(&head, &body)?;
        Ok(Self { head, body, starts })
    }

    pub fn head(&self) -> &Head {
        &self.head
    }

    /// All entries. After an error there are no more.
    pub fn entries(&self) -> Entries<'_> {
        Entries::new(&self.body, self.head.first)
    }

    /// The entries from key number `key` on, that keyframe first. A key that
    /// does not exist gives one error.
    pub fn entries_from(&self, key: usize) -> Entries<'_> {
        let from = self.head.keys.get(key).zip(self.starts.get(key));
        from.and_then(|(point, start)| {
            let rest = self.body.get(usize::try_from(point.offset).ok()?..)?;
            Some(Entries::new(rest, *start))
        })
        .unwrap_or(Entries {
            state: State::Failed(Error::Invalid("key number")),
        })
    }

    /// The last keyframe at `at` or before, or the first if there is none:
    /// where to start in order to show that moment.
    pub fn key_before(&self, at: Moment) -> usize {
        self.head
            .keys
            .partition_point(|key| key.at <= at)
            .saturating_sub(1)
    }
}

/// The head alone: terminal content never reaches a log.
impl fmt::Debug for Segment {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.head, out)
    }
}

/// Walks the entries without decoding them, but for the first three, holds them
/// against the head and returns the position before each key.
fn check_body(head: &Head, body: &[u8]) -> Result<Vec<Cursor>> {
    let mut from = Reader::new(body);
    let mut cursor = head.first;
    let mut keys = head.keys.iter();
    let mut starts = Vec::with_capacity(head.keys.len());
    let mut raw_bytes = 0;
    while !from.is_empty() {
        let offset = (body.len() - from.remaining()) as u64;
        let before = cursor;
        let place = before.seq - head.first.seq;
        if place < 3 {
            let event = { before }.read(&mut from.clone())?.event;
            if !event.is_some_and(|event| fits(place, &event)) {
                return Err(Error::Invalid("segment start"));
            }
        }
        match cursor.skip(&mut from)? {
            Skipped::Keyframe => {
                let found = KeyPoint {
                    offset,
                    at: cursor.at,
                    seq: before.seq,
                };
                if keys.next() != Some(&found) {
                    return Err(Error::Invalid("segment keys"));
                }
                starts.push(before);
            }
            Skipped::Sent(bytes) => raw_bytes += bytes as u64,
            Skipped::Other => {}
        }
    }
    if keys.next().is_some() {
        return Err(Error::Invalid("segment keys"));
    }
    if cursor != head.last {
        return Err(Error::Invalid("segment end"));
    }
    if raw_bytes != head.raw_bytes {
        return Err(Error::Invalid("segment size"));
    }
    Ok(starts)
}

/// Entries of a segment, decoded one at a time.
pub struct Entries<'a> {
    state: State<'a>,
}

enum State<'a> {
    Reading(Reader<'a>, Cursor),
    Failed(Error),
    Done,
}

impl<'a> Entries<'a> {
    fn new(rest: &'a [u8], cursor: Cursor) -> Self {
        Self {
            state: State::Reading(Reader::new(rest), cursor),
        }
    }
}

impl Iterator for Entries<'_> {
    type Item = Result<Decoded>;

    fn next(&mut self) -> Option<Self::Item> {
        match std::mem::replace(&mut self.state, State::Done) {
            State::Reading(mut rest, mut cursor) if !rest.is_empty() => {
                let entry = cursor.read(&mut rest);
                if entry.is_ok() {
                    self.state = State::Reading(rest, cursor);
                }
                Some(entry)
            }
            State::Failed(error) => Some(Err(error)),
            State::Reading(..) | State::Done => None,
        }
    }
}

impl std::iter::FusedIterator for Entries<'_> {}

#[cfg(all(test, feature = "write"))]
#[path = "segment_tests.rs"]
mod tests;
