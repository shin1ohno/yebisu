//! The JSON a core sends, as far as a recorder reads it. Everything in it is
//! untrusted: unknown fields are ignored, long ones are cut, and what a program
//! says about itself is only ever text.

use crate::{Error, Result};
use serde::{Deserialize, Deserializer, de::IgnoredAny};
use serde_json::{Value, value::RawValue};
use std::collections::BTreeMap;
use yebisu_recall::model::{Foreground, MAX_ITEMS, MAX_TEXT, Moment, Origin, Record, Status};

/// The protocol generation this recorder speaks.
pub const GENERATION: u32 = 1;

/// `major.minor.patch` of a core; an unreadable one counts as unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(['.', '-', '+']).map(str::parse);
        match (parts.next(), parts.next(), parts.next()) {
            (Some(Ok(major)), Some(Ok(minor)), Some(Ok(patch))) => Some(Self(major, minor, patch)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Hello {
    pub generation: u32,
    pub version: String,
    pub core: Identity,
    #[serde(default)]
    pub framed: bool,
    #[serde(default)]
    pub features: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Identity {
    pub id: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct ServerStatus {
    pub pid: u32,
    pub uptime_ms: u64,
}

/// A terminal as the core lists it. `null` and a missing field are the same.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Terminal {
    #[serde(deserialize_with = "or_default")]
    pub address: String,
    #[serde(deserialize_with = "or_default")]
    pub name: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub labels: BTreeMap<String, String>,
    #[serde(deserialize_with = "or_default")]
    pub argv: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    pub cwd: String,
    /// `live` or `finished`.
    #[serde(deserialize_with = "or_default")]
    pub state: String,
    #[serde(deserialize_with = "or_default")]
    pub pid: Option<u32>,
    #[serde(deserialize_with = "or_default")]
    pub exit_code: Option<i32>,
    #[serde(deserialize_with = "or_default")]
    pub signal: Option<i32>,
    #[serde(deserialize_with = "or_default")]
    pub reason: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub created_ms: u64,
    #[serde(deserialize_with = "or_default")]
    pub finished_ms: Option<u64>,
    #[serde(deserialize_with = "or_default")]
    pub cols: u16,
    #[serde(deserialize_with = "or_default")]
    pub rows: u16,
    #[serde(deserialize_with = "or_default")]
    pub status: Option<Report>,
    #[serde(deserialize_with = "or_default")]
    pub turn: u64,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub parent: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub foreground: Option<Program>,
}

impl Terminal {
    pub fn is_live(&self) -> bool {
        self.state == "live"
    }

    /// Whether it runs on the core that lists it, not on a machine behind it.
    pub fn is_local(&self) -> bool {
        !self.address.is_empty() && !self.address.contains('/')
    }

    pub fn created(&self) -> Moment {
        Moment(self.created_ms)
    }

    /// Whether its program can be watched; a kept one that died cannot until
    /// its shell runs.
    pub fn has_program(&self) -> bool {
        self.is_live() && (self.pid.is_some() || self.reason.is_none())
    }

    pub fn record(&self, session: &str, core: &str) -> Record {
        Record {
            origin: Origin::Core,
            session: cut(session),
            core: cut(core),
            address: cut(&self.address),
            created: self.created(),
            name: self.name.as_deref().map(cut),
            argv: self.argv.iter().take(MAX_ITEMS).map(|a| cut(a)).collect(),
            cwd: cut(&self.cwd),
            labels: self
                .labels
                .iter()
                .take(MAX_ITEMS)
                .map(|(key, value)| (cut(key), cut(value)))
                .collect(),
            parent: self.parent.as_deref().map(cut),
            cols: self.cols,
            rows: self.rows,
        }
    }
}

/// How a program ended: the data of `finished` and `lost`, and what a stream closes with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct End {
    #[serde(deserialize_with = "or_default")]
    pub exit_code: Option<i32>,
    #[serde(deserialize_with = "or_default")]
    pub signal: Option<i32>,
    #[serde(deserialize_with = "or_default")]
    pub reason: String,
    #[serde(deserialize_with = "or_default")]
    pub finished_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Report {
    #[serde(deserialize_with = "or_default")]
    pub state: String,
    #[serde(deserialize_with = "or_default")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub progress: Option<u8>,
    #[serde(deserialize_with = "or_default")]
    pub app: String,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub msg: String,
}

impl Report {
    pub fn status(&self) -> Status {
        Status {
            app: cut(&self.app),
            state: cut(&self.state),
            kind: self.kind.as_deref().map(cut),
            msg: cut(&self.msg),
            progress: self.progress,
            title: cut(&self.title),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Program {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub argv: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    pub cwd: String,
}

impl Program {
    pub fn foreground(&self) -> Foreground {
        Foreground {
            name: cut(&self.name),
            argv: self.argv.iter().take(MAX_ITEMS).map(|a| cut(a)).collect(),
            cwd: cut(&self.cwd),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    /// The channel of the event stream; absent in `missed`.
    pub channel: Option<u32>,
    pub terminals: Vec<Terminal>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Attached {
    pub channel: u32,
    pub terminal: Terminal,
    /// The stream carries its size changes in order with its output.
    #[serde(default)]
    pub size_control: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReadText {
    pub text: String,
    #[serde(default)]
    pub complete: bool,
}

/// The end of a wait for output.
#[derive(Debug, Clone, Deserialize)]
pub struct Waited {
    #[serde(default)]
    pub reason: String,
}

/// One fact about one terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Created(Box<Terminal>),
    /// A kept terminal has a new program.
    Restarted(Box<Terminal>),
    /// A kept terminal's program died; a shell will replace it.
    Lost(End),
    Finished(End),
    Removed,
    Status(Option<Report>),
    Turn(u64),
    Title(String),
    Labels(BTreeMap<String, String>),
    Size {
        cols: u16,
        rows: u16,
    },
    Foreground(Option<Program>),
}

#[derive(Debug, Clone)]
pub enum Notice {
    Changed {
        address: String,
        change: Change,
    },
    /// The core dropped events; this is everything it knows now.
    Missed(Snapshot),
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(default)]
    method: String,
    #[serde(borrow, default)]
    params: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct EventLine<'a> {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    terminal: Option<String>,
    #[serde(borrow, default)]
    data: Option<&'a RawValue>,
}

/// Reads one line of the event stream; `None` for what a recorder ignores:
/// heartbeats, documents, other machines, and kinds added later.
pub fn notice(line: &[u8]) -> Result<Option<Notice>> {
    const WHAT: &str = "event";
    let line: Line<'_> = parse(line, WHAT)?;
    let Some(params) = line.params.map(RawValue::get) else {
        return Ok(None);
    };
    match line.method.as_str() {
        "event" => {}
        "missed" => return parse(params.as_bytes(), WHAT).map(Notice::Missed).map(Some),
        _ => return Ok(None),
    }
    let event: EventLine<'_> = parse(params.as_bytes(), WHAT)?;
    let Some(address) = event.terminal.filter(|a| !a.is_empty() && !a.contains('/')) else {
        return Ok(None);
    };
    let data = event.data.map_or("{}", RawValue::get).as_bytes();
    let change = match event.kind.as_str() {
        "created" => Change::Created(parse(data, WHAT)?),
        "restarted" => Change::Restarted(parse(data, WHAT)?),
        "lost" => Change::Lost(parse(data, WHAT)?),
        "finished" => Change::Finished(parse(data, WHAT)?),
        "removed" => Change::Removed,
        "status" => Change::Status(parse::<Field>(data, WHAT)?.status),
        "turn" => Change::Turn(parse::<Field>(data, WHAT)?.turn),
        "title" => Change::Title(parse::<Field>(data, WHAT)?.title),
        "labels" => Change::Labels(parse::<Field>(data, WHAT)?.labels),
        "size" => {
            let Field { cols, rows, .. } = parse(data, WHAT)?;
            Change::Size { cols, rows }
        }
        // Without a program its data is `null`.
        "foreground" => Change::Foreground(
            event
                .data
                .map(|data| parse(data.get().as_bytes(), WHAT))
                .transpose()?,
        ),
        _ => return Ok(None),
    };
    Ok(Some(Notice::Changed { address, change }))
}

/// The fields of the small events, whichever of them an event has.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Field {
    status: Option<Report>,
    #[serde(deserialize_with = "or_default")]
    turn: u64,
    #[serde(deserialize_with = "or_default")]
    title: String,
    #[serde(deserialize_with = "or_default")]
    labels: BTreeMap<String, String>,
    #[serde(deserialize_with = "or_default")]
    cols: u16,
    #[serde(deserialize_with = "or_default")]
    rows: u16,
}

/// Why the core refused a call, in its own short word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl Refusal {
    pub fn is(&self, kind: &str) -> bool {
        self.0 == kind
    }
}

/// The answer to a call, not yet read.
pub struct Reply<'a> {
    pub id: u64,
    pub result: Result<&'a RawValue, Refusal>,
}

#[derive(Deserialize)]
struct RawReply<'a> {
    #[serde(default)]
    id: Option<u64>,
    #[serde(borrow, default)]
    result: Option<&'a RawValue>,
    #[serde(default)]
    error: Option<RawError>,
}

#[derive(Deserialize)]
struct RawError {
    #[serde(default)]
    data: Option<ErrorData>,
}

#[derive(Deserialize)]
struct ErrorData {
    #[serde(default)]
    kind: String,
}

/// Reads a message on channel 0; `None` when it answers nothing.
pub fn reply(message: &[u8]) -> Result<Option<Reply<'_>>> {
    let raw: RawReply<'_> = parse(message, "reply")?;
    let Some(id) = raw.id else {
        return Ok(None);
    };
    let result = match (raw.error, raw.result) {
        (Some(error), _) => Err(Refusal(error.data.map(|d| d.kind).unwrap_or_default())),
        (None, Some(result)) => Ok(result),
        (None, None) => return Err(Error::Protocol("reply")),
    };
    Ok(Some(Reply { id, result }))
}

/// A call as the core reads it.
pub fn call(id: u64, method: &str, params: &Value) -> Vec<u8> {
    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        .to_string()
        .into_bytes()
}

pub fn parse<'a, T: Deserialize<'a>>(bytes: &'a [u8], what: &'static str) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|_| Error::Protocol(what))
}

/// A field that is `null` or of an unexpected kind takes its default.
fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    from: D,
) -> Result<T, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Loose<T> {
        Known(T),
        Other(IgnoredAny),
    }
    Ok(match Loose::deserialize(from)? {
        Loose::Known(value) => value,
        Loose::Other(_) => T::default(),
    })
}

fn cut(text: &str) -> String {
    text[..text.floor_char_boundary(MAX_TEXT)].to_owned()
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
