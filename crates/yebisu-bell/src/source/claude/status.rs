//! What a Claude Code session says about itself in
//! `$CLAUDE_CONFIG_DIR/sessions/PID.json`, the file behind `claude agents`.
//!
//! It changes from `waiting` to `busy` about 20 ms after a key at the terminal
//! (measured with 2.1.358). Its form is not promised; when the file is missing
//! or different, nothing follows from it.

use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::Read as _,
    path::{Path, PathBuf},
};

const MAX_FILE: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// At least one dialog of the session is open.
    Waiting,
    Busy,
    Other,
}

/// Where the session of a hook describes itself. `env` and `parent` are what
/// the hook client reported.
pub fn file(env: &BTreeMap<String, String>, parent: Option<u32>) -> Option<PathBuf> {
    let directory = match env.get("CLAUDE_CONFIG_DIR") {
        Some(directory) => PathBuf::from(directory),
        None => Path::new(env.get("HOME")?).join(".claude"),
    };
    let pid = env
        .get("CLAUDE_PID")
        .and_then(|pid| pid.parse::<u32>().ok())
        .or(parent)?;
    directory
        .is_absolute()
        .then(|| directory.join("sessions").join(format!("{pid}.json")))
}

/// Reads the file if it is a regular one and describes this very session; the
/// number of an ended process may belong to another one by now.
pub fn read(file: &Path, session: &str) -> Option<Status> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct File {
        session_id: String,
        status: String,
    }
    if !std::fs::symlink_metadata(file).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(MAX_FILE)
        .read_to_end(&mut bytes)
        .ok()?;
    let known: File = serde_json::from_slice(&bytes).ok()?;
    (known.session_id == session).then_some(match known.status.as_str() {
        "waiting" => Status::Waiting,
        "busy" => Status::Busy,
        _ => Status::Other,
    })
}
