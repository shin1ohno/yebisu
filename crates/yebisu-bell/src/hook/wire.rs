//! What the hook client and the listener say to each other over `bell.sock`:
//! JSON values, each behind its length as four big-endian bytes.
//!
//! ```text
//! client                         listener
//! Hello            ──────────▶
//!                  ◀──────────   Hold, or Release
//!                  ◀──────────   Write { line }, or Release, or the end
//! Writing          ──────────▶   (from here on the outcome can be unknown)
//! Written          ──────────▶   the agent has the answer
//! ```

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const VERSION: u8 = 1;
/// The largest hook input that is read at all.
pub const MAX_PAYLOAD: usize = 8 * 1024 * 1024;
/// A hello is its payload and a little more; an answer may echo the payload.
pub const MAX_FRAME: usize = MAX_PAYLOAD + 256 * 1024;
/// What a client says after its hello is a word.
pub const MAX_NOTE: usize = 256;
pub const PERMISSION_REQUEST: &str = "PermissionRequest";
/// The end of a session's own turn, or of a subagent's when it names one.
pub const STOP: &str = "Stop";

/// The first frame of every client.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello<P> {
    pub v: u8,
    pub event: String,
    /// The hook input: whole for a question, with the last message for the end
    /// of a turn, only the identifying fields for everything else.
    pub payload: P,
    /// The variables of [`super::process::variables`] that are set.
    pub env: BTreeMap<String, String>,
    pub pid: u32,
    /// Start of the client on the kernel's clock, where that can be read.
    pub started: Option<u64>,
    /// The client's ancestors, nearest first. The first one is the agent.
    pub parents: Vec<Parent>,
}

/// One ancestor. Its arguments stay in the client: they can hold a prompt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parent {
    pub pid: u32,
    pub started: Option<u64>,
    pub name: String,
    /// Whether it was started to print one result and exit (`claude -p`).
    /// `None` when this system does not show the arguments.
    pub print: Option<bool>,
}

impl<P> Hello<P> {
    /// Whether the session has a dialog that somebody could answer. `claude -p`
    /// and embedding programs have none, and waiting would only stop them.
    ///
    /// The agent says it itself in a variable, also when it was started by
    /// another agent (measured with Claude Code 2.1.358). Its arguments serve
    /// versions that do not; `None` when they cannot be read here either.
    pub fn asks_somebody(&self) -> Option<bool> {
        let entry = self.env.get("CLAUDE_CODE_ENTRYPOINT");
        match self.parents.first().and_then(|agent| agent.print) {
            Some(true) => Some(false),
            print => entry
                .map(|entry| entry == "cli")
                .or(print.map(|print| !print)),
        }
    }

    /// Whether it is a background session. It inherited the variables of the
    /// terminal it was started from, but does not run there.
    pub fn is_detached(&self) -> bool {
        self.env.contains_key("CLAUDE_JOB_DIR")
    }

    /// The process that asks.
    pub fn agent(&self) -> Option<u32> {
        self.named_agent()
            .or_else(|| self.parents.first().map(|agent| agent.pid))
    }

    fn named_agent(&self) -> Option<u32> {
        self.env.get("CLAUDE_PID").and_then(|pid| pid.parse().ok())
    }

    /// The same, but only if the client has seen it among its ancestors. The
    /// variable alone can name a process that never was the agent.
    pub fn seen_agent(&self) -> Option<&Parent> {
        match self.named_agent() {
            Some(pid) => self.parents.iter().find(|parent| parent.pid == pid),
            None => self.parents.first(),
        }
    }
}

/// What the listener tells a waiting client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Order {
    /// The question is being shown; wait. A client whose waiting hides the
    /// dialog hears this again and again, and leaves when it stops.
    Hold,
    /// Go away silently.
    Release,
    /// Print this line, then go away.
    Write { line: String },
}

/// What a client says after its hello.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "snake_case")]
pub enum Note {
    /// It is about to print. Without this note, nothing was printed.
    Writing,
    Written,
    /// It did not print the whole line, so the agent ignores it.
    NotWritten,
    Left {
        why: Left,
    },
}

/// Why a client left without an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Left {
    /// The agent stopped it: the question was refused or interrupted at the
    /// terminal, or the session ends.
    Stopped,
    /// The agent is gone.
    ParentGone,
    /// The agent no longer reads the output.
    OutputClosed,
}

/// Reads one value, which is always an object. The derived readers would also
/// take a list with the same values for one.
pub fn parse<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Option<T> {
    let first = bytes.iter().find(|byte| !byte.is_ascii_whitespace());
    if first != Some(&b'{') {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

/// One frame, or `None` when the value does not fit.
pub fn frame<T: Serialize>(value: &T, limit: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; 4];
    serde_json::to_writer(&mut bytes, value).ok()?;
    let length = bytes.len() - 4;
    if length > limit {
        return None;
    }
    bytes[..4].copy_from_slice(&u32::try_from(length).ok()?.to_be_bytes());
    Some(bytes)
}

/// Bytes that cannot be a frame of this protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Garbage;

/// Collects bytes until frames are complete.
#[derive(Debug, Default)]
pub struct Frames(Vec<u8>);

impl Frames {
    /// Where received bytes go.
    pub fn buffer(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }

    /// Takes the next complete frame, if there is one.
    pub fn next(&mut self, limit: usize) -> Result<Option<Vec<u8>>, Garbage> {
        let Some((head, rest)) = self.0.split_first_chunk::<4>() else {
            return Ok(None);
        };
        let length = usize::try_from(u32::from_be_bytes(*head)).map_err(|_| Garbage)?;
        if length > limit {
            return Err(Garbage);
        }
        if rest.len() < length {
            return Ok(None);
        }
        let tail = self.0.split_off(4 + length);
        let mut frame = std::mem::replace(&mut self.0, tail);
        frame.drain(..4);
        Ok(Some(frame))
    }
}
