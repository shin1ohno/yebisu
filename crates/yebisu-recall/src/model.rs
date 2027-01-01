//! What a recording says: terminals, moments and events. Every part shares
//! these types; `docs/night-replay.md` defines their meaning.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt};

/// Bytes of one event's payload. A first paint is the largest: the core sends
/// at most 4 MiB, and a recording keeps output in pieces far smaller.
pub const MAX_PAYLOAD: usize = 16 << 20;
/// Bytes of one name, path, title or message.
pub const MAX_TEXT: usize = 64 << 10;
/// Entries of an argument vector or a label map.
pub const MAX_ITEMS: usize = 4096;

/// A recorder's own identity: random, made once per host and account.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostId(pub [u8; 16]);

/// One terminal for ever, even after its address is used again.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TerminalUid(pub [u8; 16]);

impl TerminalUid {
    /// `source` names the core (or the session record file) the terminal is
    /// from; `address` is its name there; `created` tells a reused one apart.
    pub fn new(host: HostId, source: &str, address: &str, created: Moment) -> Self {
        let mut hash = Sha256::new();
        hash.update(host.0);
        for part in [source, address] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
        hash.update(created.0.to_le_bytes());
        let mut uid = [0; 16];
        uid.copy_from_slice(&hash.finalize()[..16]);
        Self(uid)
    }
}

macro_rules! hex_identity {
    ($name:ident) => {
        impl fmt::Display for $name {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.iter().try_for_each(|byte| write!(out, "{byte:02x}"))
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(self, out)
            }
        }
        impl std::str::FromStr for $name {
            type Err = Error;
            fn from_str(text: &str) -> Result<Self> {
                let invalid = Error::Invalid(stringify!($name));
                if text.len() != 32 || !text.is_ascii() {
                    return Err(invalid);
                }
                let mut id = [0; 16];
                for (slot, at) in id.iter_mut().zip((0..32).step_by(2)) {
                    *slot = u8::from_str_radix(&text[at..at + 2], 16)
                        .map_err(|_| Error::Invalid(stringify!($name)))?;
                }
                Ok(Self(id))
            }
        }
        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                to.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                String::deserialize(from)?
                    .parse()
                    .map_err(serde::de::Error::custom)
            }
        }
    };
}
hex_identity!(HostId);
hex_identity!(TerminalUid);

/// Milliseconds since the Unix epoch on the recording host.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Moment(pub u64);

impl Moment {
    pub fn since(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }

    pub fn plus(self, ms: u64) -> Self {
        Self(self.0.saturating_add(ms))
    }
}

/// Where something is in a recording: what a search hit, a line of evidence
/// and the player exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Place {
    pub uid: TerminalUid,
    pub at: Moment,
    pub seq: u64,
}

/// Where a terminal's content came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// A herdr-core terminal, byte for byte.
    #[default]
    Core,
    /// A Herdr 1 pane, as frames of its surface.
    Herdr1,
    /// A Claude Code session record imported as text; it does not replay.
    ClaudeRecord,
    /// A Codex session record imported as text; it does not replay.
    CodexRecord,
}

impl Origin {
    /// Whether it is of a terminal, whose screens replay, and not text alone.
    pub fn replays(self) -> bool {
        matches!(self, Self::Core | Self::Herdr1)
    }
}

/// What is known about a terminal when recording starts, and again whenever
/// it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub origin: Origin,
    /// The core's session name, the pane's workspace, or the record's file.
    pub session: String,
    /// The core's own id, which survives its restarts.
    pub core: String,
    pub address: String,
    pub created: Moment,
    pub name: Option<String>,
    pub argv: Vec<String>,
    pub cwd: String,
    pub labels: BTreeMap<String, String>,
    /// The address of the terminal that started this one, in the same core.
    pub parent: Option<String>,
    pub cols: u16,
    pub rows: u16,
}

/// The program in the foreground of a terminal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Foreground {
    pub name: String,
    pub argv: Vec<String>,
    pub cwd: String,
}

/// A program's own report of itself (OSC 7501), in its words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub app: String,
    /// `working`, `blocked`, `idle`, `done`, `error`, or a word added later.
    pub state: String,
    /// `permission`, `question` or `auth` when blocked.
    pub kind: Option<String>,
    pub msg: String,
    pub progress: Option<u8>,
    pub title: String,
}

/// Why the bytes so far were replaced by a drawing of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaintReason {
    /// The recorder attached for the first time.
    Attached,
    /// The recorder attached again after its link or the core went away.
    AttachedAgain,
    /// The core dropped what the recorder had not read and drew the screen.
    FellBehind,
    /// The core drew the screen for a reason of its own; nothing was lost.
    Redrawn,
    /// The recorder's own drawing at the start of a segment; adds nothing.
    Keyframe,
}

/// Why bytes may be missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapCause {
    /// The terminal ran before anything recorded it.
    BeforeRecording,
    /// The recorder was not running.
    RecorderDown,
    /// The connection to the core broke and was made again.
    LinkLost,
    /// The core restarted.
    CoreRestarted,
    /// The core dropped output the recorder had not read in time.
    FellBehind,
    /// The disk was full or refused a write.
    StorageFull,
    /// The owner paused this terminal.
    Paused,
    /// The host stopped, slept or crashed.
    HostDown,
    /// The recorder's screen and the core's disagreed; the cause is unknown.
    Unexplained,
    /// Nothing failed: to join the terminal would have changed its size, so its
    /// screen was read from time to time, and what it showed between two looks is
    /// not recorded. One gap goes on over many looks.
    ScreensOnly,
}

/// A stretch whose output is not, or may not be, complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    pub cause: GapCause,
    pub from: Moment,
    pub to: Moment,
    /// Lines known to be lost; `Some(0)` means that certainly nothing was
    /// printed meanwhile, `None` that nobody can tell.
    pub lines: Option<u64>,
}

impl Gap {
    /// Takes in a later gap of the same terminal that this one runs into, with the
    /// same cause. What goes on for a night is written with every segment, and is
    /// one loss.
    pub fn take_in(&mut self, next: &Self) -> bool {
        let is_covered = |gap: &Self| gap.lines == Some(0);
        let joins = self.cause == next.cause
            && is_covered(self) == is_covered(next)
            && self.from <= next.from
            && next.from <= self.to;
        if joins {
            self.to = self.to.max(next.to);
            let lines = self.lines.zip(next.lines);
            self.lines = lines.map(|(one, other)| one.saturating_add(other));
        }
        joins
    }

    /// The gaps of one terminal in order, those that run into each other as one.
    pub fn joined(mut gaps: Vec<Self>) -> Vec<Self> {
        gaps.sort_by_key(|gap| (gap.from, gap.to));
        let mut joined: Vec<Self> = Vec::new();
        for gap in gaps {
            // Another cause may have come in between.
            let last = joined.iter_mut().rev().take(8);
            if !last.into_iter().any(|last| last.take_in(&gap)) {
                joined.push(gap);
            }
        }
        joined
    }
}

/// One thing that happened in a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The terminal as listed; the first event of every recording, and again
    /// when its name, labels or directory change.
    Record(Box<Record>),
    /// Bytes the program wrote, in order, masked.
    Output(Vec<u8>),
    /// Bytes that draw the whole screen (and any history before it) from
    /// nothing: the emulator is reset first.
    Paint {
        reason: PaintReason,
        bytes: Vec<u8>,
    },
    Size {
        cols: u16,
        rows: u16,
    },
    Title(String),
    /// `None` when the program no longer reports.
    Status(Option<Box<Status>>),
    /// The program finished a turn; the core counts them.
    Turn(u64),
    Foreground(Option<Box<Foreground>>),
    Gap(Gap),
    Paused,
    Resumed,
    /// The program ended; `reason` is the core's word for it.
    Ended {
        code: Option<i32>,
        signal: Option<i32>,
        reason: String,
    },
    /// The wall clock stepped back from here; moments stay monotonic.
    Clock(Moment),
    /// The recorder compared its own screen with the core's: rows that differed.
    Compared {
        rows: u16,
        differed: u16,
    },
}

/// An event and its place in one terminal's recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub at: Moment,
    pub seq: u64,
    pub event: Event,
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
