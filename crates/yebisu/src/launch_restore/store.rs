//! `yebisu-connections.json` in the state directory, beside the saved hosts.
//! Read once at launch and written by one thread, newest record first, so
//! the UI thread never touches the disk.
use super::{Entry, Record};
use crate::shell::HerdrKind;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
};

const FILE: &str = "yebisu-connections.json";
const PENDING: &str = "yebisu-connections.pending";
/// Present while a launch is not yet stable (`guard.rs`).
const MARK: &str = "yebisu-launch-unfinished";
const MAX_BYTES: usize = 65_536;
/// The saved-hosts limit (`hosts.rs`), once per Herdr.
const MAX_OTHERS: usize = 64;
const MAX_HOST_BYTES: usize = 1024;

fn invalid(message: &str) -> crate::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message).into()
}

fn kind_name(kind: HerdrKind) -> &'static str {
    match kind {
        HerdrKind::Herdr1 => "herdr1",
        HerdrKind::Herdr2 => "herdr2",
    }
}

fn entry_json(entry: &Entry) -> serde_json::Value {
    serde_json::json!({
        "host": entry.host,
        "kind": kind_name(entry.kind),
        "space": entry.space,
    })
}

pub(super) fn encode(record: &Record) -> Vec<u8> {
    serde_json::json!({
        "version": 1,
        "selected": record.selected.as_ref().map(entry_json),
        "others": record.others.iter().map(entry_json).collect::<Vec<_>>(),
    })
    .to_string()
    .into_bytes()
}

/// A space name the Herdr 2 connect command accepts (as `core::poll` checks
/// the names a host lists).
fn valid_space(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && !name.chars().any(char::is_control)
        && sheprd_client::core_connect_command(name).is_ok()
}

fn decode_entry(value: &serde_json::Value) -> crate::Result<Entry> {
    let host = value["host"]
        .as_str()
        .filter(|host| {
            !host.is_empty() && host.len() <= MAX_HOST_BYTES && !host.chars().any(char::is_control)
        })
        .ok_or_else(|| invalid("invalid host"))?;
    let kind = match value["kind"].as_str() {
        Some("herdr1") => HerdrKind::Herdr1,
        Some("herdr2") => HerdrKind::Herdr2,
        _ => return Err(invalid("invalid Herdr kind")),
    };
    let space = match &value["space"] {
        serde_json::Value::Null => None,
        serde_json::Value::String(space) if valid_space(space) => Some(space.clone()),
        _ => return Err(invalid("invalid space")),
    };
    if (kind == HerdrKind::Herdr2) != space.is_some() {
        return Err(invalid("a space belongs to Herdr 2 only"));
    }
    Ok(Entry {
        host: host.to_owned(),
        kind,
        space,
    })
}

pub(super) fn decode(bytes: &[u8]) -> crate::Result<Record> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid("launch record too large"));
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| invalid(&e.to_string()))?;
    if value["version"] != 1 {
        return Err(invalid("unsupported launch record version"));
    }
    let selected = match &value["selected"] {
        serde_json::Value::Null => None,
        entry => Some(decode_entry(entry)?),
    };
    let others = value["others"]
        .as_array()
        .ok_or_else(|| invalid("missing others"))?;
    if others.len() > MAX_OTHERS {
        return Err(invalid("too many connections"));
    }
    Ok(Record {
        selected,
        others: others
            .iter()
            .map(decode_entry)
            .collect::<crate::Result<_>>()?,
    })
}

/// `None`: no record yet (first launch, or a build before this one).
pub(super) fn load(root: &Path) -> crate::Result<Option<Record>> {
    match fs::read(root.join(FILE)) {
        Ok(bytes) => decode(&bytes).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn save(root: &Path, record: &Record) -> crate::Result<()> {
    Ok(crate::persist::write_atomic(
        root,
        FILE,
        PENDING,
        &encode(record),
    )?)
}

/// Marks the launch as unfinished before it opens anything. True when the
/// launch before left its mark. A mark that cannot be written protects
/// nothing, and the launch goes on.
pub(super) fn begin(root: &Path) -> bool {
    let unfinished = root.join(MARK).exists();
    if !unfinished {
        set_mark(root, true);
    }
    unfinished
}

fn set_mark(root: &Path, mark: bool) {
    let path = root.join(MARK);
    let result = if mark {
        fs::create_dir_all(root).and_then(|()| fs::write(&path, b""))
    } else {
        match fs::remove_file(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    };
    if let Err(error) = result {
        tracing::warn!(%error, mark, "launch mark not changed");
    }
}

enum Change {
    Record(Record),
    /// The background time is given back once the mark is on disk.
    Mark(bool, Option<Hold>),
    #[cfg(test)]
    Pause(mpsc::Receiver<()>),
}

/// Background time the system granted; dropping it, on any thread, ends it.
pub(super) type Hold = Box<dyn Send>;

/// The one thread that writes the record and the mark; a burst of changes
/// writes each once.
pub(crate) struct Writer(mpsc::Sender<Change>);

impl Writer {
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(super) fn start(root: PathBuf) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<Change>();
        std::thread::Builder::new()
            .name("yebisu-launch-record".into())
            .spawn(move || {
                while let Ok(first) = receiver.recv() {
                    let (mut record, mut mark) = (None, None);
                    let mut holds = Vec::new();
                    for change in std::iter::once(first).chain(receiver.try_iter()) {
                        match change {
                            Change::Record(newer) => record = Some(newer),
                            Change::Mark(newer, hold) => {
                                mark = Some(newer);
                                holds.extend(hold);
                            }
                            #[cfg(test)]
                            Change::Pause(until) => drop(until.recv()),
                        }
                    }
                    // The mark first: the app may be suspended at any moment.
                    if let Some(mark) = mark {
                        set_mark(&root, mark);
                    }
                    drop(holds);
                    if let Some(Err(error)) = record.map(|record| save(&root, &record)) {
                        tracing::warn!(%error, "launch record not saved");
                    }
                }
            })?;
        Ok(Self(sender))
    }

    pub(super) fn send(&self, record: Record) {
        self.queue(Change::Record(record));
    }

    pub(super) fn mark(&self, mark: bool, hold: Option<Hold>) {
        self.queue(Change::Mark(mark, hold));
    }

    /// Stops the thread until the answer is dropped or sent to.
    #[cfg(test)]
    pub(super) fn pause(&self) -> mpsc::Sender<()> {
        let (resume, until) = mpsc::channel();
        self.queue(Change::Pause(until));
        resume
    }

    fn queue(&self, change: Change) {
        if self.0.send(change).is_err() {
            tracing::warn!("launch record writer stopped");
        }
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
