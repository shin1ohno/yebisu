//! What this iPad read, and the file that keeps it over a restart.
use super::{AgentKey, Herdr, MAX_EPOCH, MAX_NAME};
use crate::{Error, Result};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Largest read-marks file, read or written.
pub const MAX_MARKS_FILE: usize = 256 * 1024;
const VERSION: u64 = 1;
const WHAT: &str = "read marks";

/// What this iPad knows about reading one agent that its host does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadMark {
    /// The agent.
    pub key: AgentKey,
    /// The daemon epoch it holds for.
    pub epoch: String,
    /// The Herdr 1 change it is about; 0 on Herdr 2.
    pub seq: u64,
    /// The last turn read here, on hosts with turns.
    pub turn: Option<u64>,
    /// The `herdr.seen` label when this was marked.
    // While the host still sends that one, `turn` is the newer answer.
    pub label: Option<u64>,
    /// Without turns: whether that change is unread.
    pub unread: bool,
}

impl ReadMark {
    /// A mark that says nothing yet.
    pub(super) fn new(key: &AgentKey, epoch: &str) -> Self {
        Self {
            key: key.clone(),
            epoch: epoch.to_owned(),
            seq: 0,
            turn: None,
            label: None,
            unread: false,
        }
    }
}

/// Every read mark, with the fields a later build put in the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadMarks {
    marks: BTreeMap<AgentKey, (ReadMark, Map<String, Value>)>,
    rest: Map<String, Value>,
}

impl ReadMarks {
    /// Reads the file's bytes; after `NewerVersion` never write that file.
    // After `Invalid` or `TooLarge` the caller may start again with none.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_MARKS_FILE {
            return Err(too_large());
        }
        let Ok(Value::Object(mut rest)) = serde_json::from_slice(bytes) else {
            return Err(Error::Invalid(WHAT));
        };
        match rest.remove("version").and_then(|version| version.as_u64()) {
            Some(VERSION) => {}
            Some(newer) if newer > VERSION => return Err(Error::NewerVersion),
            _ => return Err(Error::Invalid(WHAT)),
        }
        let Some(Value::Array(list)) = rest.remove("marks") else {
            return Err(Error::Invalid(WHAT));
        };
        let marks = list
            .into_iter()
            .map(|value| {
                let (mark, rest) = read(value).ok_or(Error::Invalid(WHAT))?;
                Ok((mark.key.clone(), (mark, rest)))
            })
            .collect::<Result<_>>()?;
        Ok(Self { marks, rest })
    }

    /// The bytes to write; when they do not fit, the largest host loses marks.
    // So a host with thousands of long names does not cost the others theirs.
    pub fn encode(&self) -> Result<Vec<u8>> {
        // A mark of an unknown epoch is left out: after a restart nothing
        // could tell whether it still holds.
        let marks = self
            .marks
            .values()
            .filter(|(mark, _)| !mark.epoch.is_empty())
            .map(|(mark, rest)| write(mark, rest))
            .collect();
        let bytes = self.file(marks)?;
        if bytes.len() <= MAX_MARKS_FILE {
            return Ok(bytes);
        }
        let empty = self.file(Vec::new())?.len();
        let room = MAX_MARKS_FILE.checked_sub(empty).ok_or_else(too_large)?;
        self.file(self.fitting(room))
    }

    fn file(&self, marks: Vec<Value>) -> Result<Vec<u8>> {
        let mut file = self.rest.clone();
        file.insert("version".into(), VERSION.into());
        file.insert("marks".into(), Value::Array(marks));
        serde_json::to_vec(&file).map_err(|_| Error::Invalid(WHAT))
    }

    /// The marks that fit in `room` bytes, those of the smallest host first.
    fn fitting(&self, mut room: usize) -> Vec<Value> {
        let mut hosts: BTreeMap<_, (usize, Vec<_>)> = BTreeMap::new();
        for (mark, rest) in self.marks.values() {
            if !mark.epoch.is_empty() {
                let value = write(mark, rest);
                // And its comma.
                let size = value.to_string().len() + 1;
                let host = hosts.entry((&mark.key.host, mark.key.herdr)).or_default();
                host.0 += size;
                host.1.push((size, value));
            }
        }
        let mut hosts: Vec<_> = hosts.into_values().collect();
        hosts.sort_by_key(|(total, _)| *total);
        let marks = hosts.into_iter().flat_map(|(_, marks)| marks);
        marks
            .filter_map(|(size, value)| {
                room = room.checked_sub(size)?;
                Some(value)
            })
            .collect()
    }

    /// Every mark, by host, Herdr and pane.
    pub fn iter(&self) -> impl Iterator<Item = &ReadMark> {
        self.marks.values().map(|(mark, _)| mark)
    }

    pub(super) fn get(&self, key: &AgentKey) -> Option<&ReadMark> {
        self.marks.get(key).map(|(mark, _)| mark)
    }

    /// Replaces or removes the mark of `key`; true when that changed it.
    pub(super) fn set(&mut self, key: &AgentKey, mark: Option<ReadMark>) -> bool {
        match (self.marks.get_mut(key), mark) {
            (None, None) => false,
            (Some(_), None) => self.marks.remove(key).is_some(),
            (Some((old, _)), Some(mark)) => {
                let changed = *old != mark;
                *old = mark;
                changed
            }
            (None, Some(mark)) => {
                self.marks.insert(key.clone(), (mark, Map::new()));
                true
            }
        }
    }

    /// Keeps the marks `keep` accepts; true when one went.
    pub(super) fn retain(&mut self, keep: impl Fn(&ReadMark) -> bool) -> bool {
        let before = self.marks.len();
        self.marks.retain(|_, (mark, _)| keep(mark));
        self.marks.len() != before
    }

    /// Gives the marks of the daemon `epoch` listed as `from` to the list
    /// `to`; where both have one, `newer` says that those of `from` count.
    /// True when one went.
    pub(super) fn rename(
        &mut self,
        from: &str,
        to: &str,
        herdr: Herdr,
        epoch: &str,
        newer: bool,
    ) -> bool {
        let ours = |mark: &ReadMark| {
            mark.key.herdr == herdr && mark.key.host == from && mark.epoch == epoch
        };
        let (moved, rest) = std::mem::take(&mut self.marks)
            .into_iter()
            .partition::<BTreeMap<_, _>, _>(|(_, (mark, _))| ours(mark));
        self.marks = rest;
        let went = !moved.is_empty();
        for (key, (mark, rest)) in moved {
            let key = AgentKey {
                host: to.to_owned(),
                ..key
            };
            let mark = ReadMark {
                key: key.clone(),
                ..mark
            };
            if newer || !self.marks.contains_key(&key) {
                self.marks.insert(key, (mark, rest));
            }
        }
        went
    }

    /// Adds the marks of `file` that `wanted` accepts, and its other fields.
    pub(super) fn add(&mut self, file: Self, wanted: impl Fn(&ReadMark) -> bool) {
        for (key, (mark, rest)) in file.marks {
            if let Some((_, own)) = self.marks.get_mut(&key) {
                *own = rest;
            } else if wanted(&mark) {
                self.marks.insert(key, (mark, rest));
            }
        }
        self.rest = file.rest;
    }
}

fn too_large() -> Error {
    Error::TooLarge {
        what: WHAT,
        limit: MAX_MARKS_FILE,
    }
}

/// One mark and its unknown fields; `None` for anything else.
fn read(value: Value) -> Option<(ReadMark, Map<String, Value>)> {
    let Value::Object(mut rest) = value else {
        return None;
    };
    let mut text = |name, limit| match rest.remove(name) {
        Some(Value::String(text)) if !text.is_empty() && text.len() <= limit => Some(text),
        _ => None,
    };
    let host = text("host", MAX_NAME)?;
    let pane = text("pane", MAX_NAME)?;
    let epoch = text("epoch", MAX_EPOCH)?;
    // Absent is fine; another type is not.
    let mut number = |name| {
        rest.remove(name)
            .map_or(Some(None), |v| v.as_u64().map(Some))
    };
    let herdr = match number("herdr")? {
        Some(1) => Herdr::One,
        Some(2) => Herdr::Two,
        _ => return None,
    };
    let seq = number("seq")?.unwrap_or(0);
    let turn = number("turn")?;
    let label = number("label")?;
    let unread = match rest.remove("unread") {
        None => false,
        Some(value) => value.as_bool()?,
    };
    let mark = ReadMark {
        key: AgentKey { host, herdr, pane },
        epoch,
        seq,
        turn,
        label,
        unread,
    };
    Some((mark, rest))
}

/// [`read`]'s form; a field that says nothing is left out.
fn write(mark: &ReadMark, rest: &Map<String, Value>) -> Value {
    let mut fields = rest.clone();
    let herdr = match mark.key.herdr {
        Herdr::One => 1,
        Herdr::Two => 2,
    };
    fields.insert("host".into(), mark.key.host.as_str().into());
    fields.insert("herdr".into(), herdr.into());
    fields.insert("pane".into(), mark.key.pane.as_str().into());
    fields.insert("epoch".into(), mark.epoch.as_str().into());
    let seq = Some(mark.seq).filter(|seq| *seq != 0);
    for (name, number) in [("seq", seq), ("turn", mark.turn), ("label", mark.label)] {
        if let Some(number) = number {
            fields.insert(name.into(), number.into());
        }
    }
    if mark.unread {
        fields.insert("unread".into(), true.into());
    }
    Value::Object(fields)
}
