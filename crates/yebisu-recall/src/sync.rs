//! What the iPad and `yebisu-recorder serve` say to each other over one SSH
//! exec channel. The iPad asks, the host answers, one answer per request, in
//! order. The rules are in docs/night-replay.md, "Sync".
//!
//! A frame is `length u32 LE, kind u8, payload`; the length counts the kind.
//! A [`Kind::Ask`] and a [`Kind::Tell`] carry JSON. A [`Kind::Data`] carries
//! file bytes and always answers a [`Ask::Get`].

use crate::{
    Error, Result,
    model::{HostId, Moment, Origin, TerminalUid},
};
use serde::{Deserialize, Serialize};

/// The newest version of these messages this build speaks.
pub const VERSION: u32 = 1;
/// Bytes of one frame after its length: an answer that lists a year of files
/// in pages stays far below it.
pub const MAX_FRAME: usize = 4 << 20;
/// Bytes of file data one [`Ask::Get`] may ask for.
pub const MAX_GET: u32 = 256 << 10;
/// Files one [`Tell::Changes`] names; the rest follow under the next cursor.
pub const MAX_CHANGES: usize = 2_000;
/// Bytes that its names may take, far less than a frame: those of some 10,000
/// terminals. Of more the newest are told.
pub const MAX_CALLED: usize = 2 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ask,
    Tell,
    Data,
}

impl Kind {
    fn code(self) -> u8 {
        match self {
            Self::Ask => 1,
            Self::Tell => 2,
            Self::Data => 3,
        }
    }

    fn from_code(code: u8) -> Result<Self> {
        match code {
            1 => Ok(Self::Ask),
            2 => Ok(Self::Tell),
            3 => Ok(Self::Data),
            _ => Err(Error::Invalid("frame kind")),
        }
    }
}

/// How the iPad names a file of a recorder. Names are made by the host from
/// ids and numbers and never contain terminal content or a path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileName {
    /// Segment `index` of a terminal.
    Segment { uid: TerminalUid, index: u32 },
    /// A search index file; `id` is new for every file ever written.
    Index { id: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: FileName,
    /// Bytes in the clear, as `get` returns them.
    pub len: u64,
    #[serde(with = "hex32")]
    pub sha256: [u8; 32],
    pub from: Moment,
    pub to: Moment,
}

/// One step of the host's list of files, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added(FileInfo),
    /// Merged into another file or past its retention: may be deleted.
    Gone(FileName),
    /// The owner forgot this terminal: must be deleted, key first.
    Forgotten(TerminalUid),
}

/// What a terminal or an imported session record is called. Text alone does not say
/// it, and a session record has nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    pub uid: TerminalUid,
    #[serde(default)]
    pub origin: Origin,
    /// Empty when nobody named it.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub address: String,
    /// The first word of its command line, or the agent of a session record.
    #[serde(default)]
    pub program: String,
    /// The folder it was started in.
    #[serde(default)]
    pub cwd: String,
    /// The first and the last moment of its text in the files of the answer.
    #[serde(default)]
    pub from: Moment,
    #[serde(default)]
    pub to: Moment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Always the first frame.
    Hello {
        version: u32,
    },
    /// The report of a night; answered from what is recorded right now.
    Report {
        from: Moment,
        to: Moment,
    },
    /// Changes after a cursor; `None` starts from nothing.
    List {
        after: Option<u64>,
    },
    Get {
        name: FileName,
        offset: u64,
        len: u32,
    },
    Control {
        action: Action,
        uid: TerminalUid,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Pause,
    Resume,
    /// Destroys the recording. The iPad deletes its copy when the change
    /// arrives, not when it asks.
    Forget,
}

/// The state of the recorder as a person should know it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Health {
    /// False when the daemon is not running: nothing new is recorded.
    pub recording: bool,
    /// The daemon's last sign of life.
    pub alive_at: Option<Moment>,
    pub terminals: u32,
    pub paused: u32,
    /// Which those are, as far as their number is sensible.
    pub paused_terminals: Vec<TerminalUid>,
    /// Losses the journal declares in the last 24 hours.
    pub gaps_today: u32,
    pub stored_bytes: u64,
    pub limit_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tell {
    Hello {
        version: u32,
        host: HostId,
        /// The host's own name, for display only.
        name: String,
        recorder: String,
        now: Moment,
        health: Health,
    },
    /// `report::Report` as JSON, so an older iPad keeps what it knows.
    Report(serde_json::Value),
    Changes {
        changes: Vec<Change>,
        /// Ask again after this; equal to the cursor asked for when nothing
        /// changed.
        next: u64,
        /// More changes wait behind `next`.
        more: bool,
        /// The cursor asked for is unknown here (the recorder was set up
        /// anew): drop every file of this host not named from now on.
        reset: bool,
        /// Whose text is in the index files among the changes. An older iPad does not
        /// read it, and an older host does not say it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        named: Vec<Called>,
    },
    Controlled {
        uid: TerminalUid,
        action: Action,
    },
    Refused {
        why: Refusal,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The version asked for is not spoken here.
    Version,
    /// No such file or terminal, or no longer.
    NotFound,
    /// A length, offset or period outside the limits.
    Limits,
    /// The recorder cannot do this now (it is stopped, or its disk is full).
    Unavailable,
    /// The frame could not be read.
    Malformed,
}

/// A frame ready to write.
pub fn frame(kind: Kind, payload: &[u8]) -> Result<Vec<u8>> {
    let len = payload.len() + 1;
    if len > MAX_FRAME {
        return Err(too_large(len as u64));
    }
    let mut out = Vec::with_capacity(len + 4);
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.push(kind.code());
    out.extend_from_slice(payload);
    Ok(out)
}

pub fn ask(message: &Ask) -> Result<Vec<u8>> {
    frame(Kind::Ask, &json(message)?)
}

pub fn tell(message: &Tell) -> Result<Vec<u8>> {
    frame(Kind::Tell, &json(message)?)
}

fn json(message: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(message).map_err(|_| Error::Invalid("sync message"))
}

fn too_large(got: u64) -> Error {
    Error::TooLarge {
        what: "sync frame",
        got,
        limit: MAX_FRAME as u64,
    }
}

/// Cuts a byte stream into frames. Memory is bounded by one frame plus what
/// the caller pushes at once.
#[derive(Debug, Default)]
pub struct Frames {
    held: Vec<u8>,
    start: usize,
}

impl Frames {
    pub fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 {
            self.held.drain(..self.start);
            self.start = 0;
        }
        self.held.extend_from_slice(bytes);
    }

    /// The next whole frame, `None` until more bytes arrive. An error is
    /// final: the stream has no next frame boundary to find.
    pub fn next_frame(&mut self) -> Result<Option<(Kind, Vec<u8>)>> {
        let waiting = &self.held[self.start..];
        let Some((head, rest)) = waiting.split_first_chunk::<4>() else {
            return Ok(None);
        };
        let len = u32::from_le_bytes(*head) as usize;
        if len > MAX_FRAME {
            return Err(too_large(len as u64));
        }
        let Some(body) = rest.get(..len) else {
            return Ok(None);
        };
        let (code, payload) = body.split_first().ok_or(Error::Invalid("sync frame"))?;
        let found = (Kind::from_code(*code)?, payload.to_vec());
        self.start += 4 + len;
        Ok(Some(found))
    }

    /// Bytes of an unfinished frame; not zero at the end of a stream means
    /// the last frame was cut.
    pub fn pending(&self) -> usize {
        self.held.len() - self.start
    }
}

pub fn read_ask(payload: &[u8]) -> Result<Ask> {
    serde_json::from_slice(payload).map_err(|_| Error::Invalid("sync request"))
}

pub fn read_tell(payload: &[u8]) -> Result<Tell> {
    serde_json::from_slice(payload).map_err(|_| Error::Invalid("sync answer"))
}

mod hex32 {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    use std::fmt::Write as _;

    pub fn serialize<S: Serializer>(bytes: &[u8; 32], to: S) -> Result<S::Ok, S::Error> {
        let mut text = String::with_capacity(64);
        for byte in bytes {
            write!(text, "{byte:02x}").map_err(serde::ser::Error::custom)?;
        }
        to.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<[u8; 32], D::Error> {
        let text = String::deserialize(from)?;
        if text.len() != 64 || !text.is_ascii() {
            return Err(D::Error::custom("not a digest"));
        }
        let mut bytes = [0; 32];
        for (slot, at) in bytes.iter_mut().zip((0..64).step_by(2)) {
            *slot = u8::from_str_radix(&text[at..at + 2], 16).map_err(D::Error::custom)?;
        }
        Ok(bytes)
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
