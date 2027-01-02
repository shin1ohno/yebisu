//! What a thread's own file says about an answered question.
//!
//! The app server tells that a request was answered, but not with what. For a
//! call that was allowed or refused, what follows shows it. For a question the
//! only sign is the result that Codex writes into the thread's file, about 8 ms
//! after the answer (measured with 0.180.0).

use serde::Deserialize;
use serde_json::Value;
use std::{
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    task::spawn_blocking,
    time::{Instant, sleep},
};

/// Bytes read of what was added since the answer. A result comes first.
const MAX_ADDED: u64 = 8 * 1024 * 1024;
const FIRST_LOOK: Duration = Duration::from_millis(5);
const LONGEST_PAUSE: Duration = Duration::from_millis(100);

/// A thread's file, and how long it was before the answer.
#[derive(Clone, Debug)]
pub(super) struct Mark {
    path: PathBuf,
    length: u64,
}

impl Mark {
    /// `None` for a path that is no regular file below `home`: the server names
    /// it, and nothing else is read for it.
    pub(super) async fn of(path: PathBuf, home: PathBuf) -> Option<Self> {
        let mark = spawn_blocking(move || {
            let (path, home) = (path.canonicalize().ok()?, home.canonicalize().ok()?);
            let file = path.metadata().ok()?;
            if !path.starts_with(home) || !file.is_file() {
                return None;
            }
            let length = file.len();
            Some(Self { path, length })
        });
        mark.await.ok()?
    }

    /// Whether the call `item` ended with `answers`. `None` when the file does
    /// not tell before `until`.
    pub(super) async fn says(self, item: String, answers: Value, until: Instant) -> Option<bool> {
        let mut pause = FIRST_LOOK;
        loop {
            sleep(pause).await;
            let (mark, item, answers) = (self.clone(), item.clone(), answers.clone());
            let look = spawn_blocking(move || {
                let added = added(&mark.path, mark.length)?;
                added.lines().find_map(|line| result(line, &item, &answers))
            });
            match look.await.ok()? {
                Some(said) => return said,
                None if Instant::now() >= until => return None,
                None => pause = (pause * 2).min(LONGEST_PAUSE),
            }
        }
    }
}

fn added(path: &Path, length: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(length)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_ADDED).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(Deserialize)]
struct Line {
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    call_id: String,
    #[serde(default)]
    output: Value,
}

/// `None` when `line` is not the result of `item`; within it, `None` when that
/// result does not say what was answered.
#[allow(clippy::option_option)]
fn result(line: &str, item: &str, answers: &Value) -> Option<Option<bool>> {
    // Most lines are about something else, and some are large.
    if !line.contains("function_call_output") {
        return None;
    }
    let payload = serde_json::from_str::<Line>(line).ok()?.payload;
    if payload.kind != "function_call_output" || payload.call_id != item {
        return None;
    }
    let output = payload.output.as_str().unwrap_or_default();
    Some(match serde_json::from_str::<Value>(output) {
        Ok(said) => Some(said == *answers),
        // Codex shortens long results.
        Err(_) if output.starts_with('{') => None,
        // "aborted by user after 1.2s"
        Err(_) => Some(false),
    })
}

#[cfg(test)]
#[path = "session_file_tests.rs"]
mod tests;
