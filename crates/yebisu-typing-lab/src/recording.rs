//! The recording format of docs/typing-lab.md: a header line, then one JSON
//! array per event.

use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sheprd_backend::ClientPaneInputEvent;
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

pub const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub v: u32,
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub argv: Vec<String>,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub lang: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typist: Option<String>,
    #[serde(default)]
    pub server: String,
    /// The profile whose jitter, loss and stalls delayed the keys while
    /// recording: `t - press` then holds that delay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplink: Option<String>,
    /// One key in twenty was written later than this after its press (ms),
    /// because the recording host was busy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy_ms: Option<u64>,
}

fn yes() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// What the recorder knows about a key beside the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// When the human pressed it (us on the recording's clock).
    pub press: u64,
    /// False for keys that are not typed into an input line.
    #[serde(default = "yes")]
    pub input: bool,
    /// Typed in a step marked secret: nothing may be predicted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub secret: bool,
    /// The script step, for `explain`.
    #[serde(default)]
    pub step: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tty {
    pub echo: bool,
    pub canon: bool,
}

impl Tty {
    /// The kernel echoes nothing and the program reads whole lines: how
    /// `getpass`, `sudo`, `ssh` and `read -s` ask for a password.
    pub fn is_password_prompt(self) -> bool {
        self.canon && !self.echo
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Output {
        t: u64,
        bytes: Vec<u8>,
    },
    Input {
        t: u64,
        event: ClientPaneInputEvent,
        note: Note,
    },
    Tty {
        t: u64,
        tty: Tty,
    },
    Foreground {
        t: u64,
        name: String,
    },
    /// The viewer changed the terminal's size.
    Size {
        t: u64,
        cols: u16,
        rows: u16,
    },
    /// The server's own final screen (`hc read`): right-trimmed lines without
    /// the empty ones at the end. A line the terminal wrapped is one.
    Screen {
        t: u64,
        sha256: String,
        rows: Vec<String>,
    },
}

impl Entry {
    pub fn time(&self) -> u64 {
        match self {
            Self::Output { t, .. }
            | Self::Input { t, .. }
            | Self::Tty { t, .. }
            | Self::Foreground { t, .. }
            | Self::Size { t, .. }
            | Self::Screen { t, .. } => *t,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recording {
    pub header: Header,
    /// In time order.
    pub entries: Vec<Entry>,
}

/// One key in twenty written this many ms late or later marks a recording.
const BUSY: u64 = 5;

impl Recording {
    /// How late one key in twenty was written, if that is late (ms). On a
    /// busy host the program sees keys late and answers late, and what is
    /// recorded is the host. A recorded network makes keys late on purpose.
    pub fn lateness(&self) -> Option<u64> {
        if self.header.uplink.is_some() {
            return None;
        }
        let keys = self.entries.iter().filter_map(|entry| match entry {
            Entry::Input { t, note, .. } => Some(t.saturating_sub(note.press) / 1000),
            _ => None,
        });
        let mut late: Vec<u64> = keys.collect();
        late.sort_unstable();
        late.get(late.len() * 95 / 100)
            .copied()
            .filter(|late| *late >= BUSY)
    }

    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(Error::at(path))?;
        Self::parse(&text, path)
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.to_text()?).map_err(Error::at(path))
    }

    pub fn parse(text: &str, path: &Path) -> Result<Self> {
        let fail = |line: usize, reason: String| Error::Recording {
            path: PathBuf::from(path),
            line: line + 1,
            reason,
        };
        let mut lines = text.lines().enumerate();
        let (_, first) = lines
            .next()
            .ok_or_else(|| fail(0, "the file is empty".to_owned()))?;
        let header: Header =
            serde_json::from_str(first).map_err(|error| fail(0, error.to_string()))?;
        if header.v != VERSION {
            return Err(fail(0, format!("format version {}", header.v)));
        }
        let mut entries: Vec<Entry> = Vec::new();
        for (index, line) in lines {
            if line.trim().is_empty() {
                continue;
            }
            let value: Value =
                serde_json::from_str(line).map_err(|error| fail(index, error.to_string()))?;
            let entry = parse_entry(&value).map_err(|reason| fail(index, reason))?;
            if entries
                .last()
                .is_some_and(|last| last.time() > entry.time())
            {
                return Err(fail(index, "earlier than the line before it".to_owned()));
            }
            entries.push(entry);
        }
        Ok(Self { header, entries })
    }

    pub fn to_text(&self) -> Result<String> {
        let mut text = serde_json::to_string(&self.header)?;
        text.push('\n');
        for entry in &self.entries {
            let value = match entry {
                Entry::Output { t, bytes } => json!(["o", t, STANDARD.encode(bytes)]),
                Entry::Input { t, event, note } => json!(["i", t, event, note]),
                Entry::Tty { t, tty } => json!(["t", t, tty]),
                Entry::Foreground { t, name } => json!(["f", t, name]),
                Entry::Size { t, cols, rows } => json!(["s", t, cols, rows]),
                Entry::Screen { t, sha256, rows } => json!(["z", t, sha256, rows]),
            };
            // Writing to a string cannot fail.
            let _ = writeln!(text, "{value}");
        }
        Ok(text)
    }
}

fn parse_entry(value: &Value) -> Result<Entry, String> {
    let part = |index: usize| value.get(index).ok_or(format!("field {index} is missing"));
    let kind = part(0)?.as_str().ok_or("the kind is not a string")?;
    let t = part(1)?.as_u64().ok_or("the time is not a number")?;
    let text = |index: usize| -> Result<String, String> {
        Ok(part(index)?
            .as_str()
            .ok_or(format!("field {index} is not a string"))?
            .to_owned())
    };
    fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
        T::deserialize(value).map_err(|error| error.to_string())
    }
    Ok(match kind {
        "o" => Entry::Output {
            t,
            bytes: STANDARD
                .decode(text(2)?)
                .map_err(|error| error.to_string())?,
        },
        "i" => Entry::Input {
            t,
            event: read(part(2)?)?,
            note: read(part(3)?)?,
        },
        "t" => Entry::Tty {
            t,
            tty: read(part(2)?)?,
        },
        "f" => Entry::Foreground { t, name: text(2)? },
        "s" => Entry::Size {
            t,
            cols: read(part(2)?)?,
            rows: read(part(3)?)?,
        },
        "z" => Entry::Screen {
            t,
            sha256: text(2)?,
            rows: read(part(3)?)?,
        },
        other => return Err(format!("unknown kind {other:?}")),
    })
}

#[cfg(test)]
#[path = "recording_tests.rs"]
mod tests;
