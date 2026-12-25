//! A directory of records, a receiver that keeps everything, and a stand-in
//! for the masking rules.

use super::{Fact, FactKind, Importer, Mask, Pace, Pass, Roots, Sink, Voice};
use std::{
    fmt::Display,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use yebisu_recall::{
    extract::Line,
    model::{HostId, Record, TerminalUid},
};

pub(super) fn ok<T, E: Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

pub(super) fn some<T>(value: Option<T>) -> T {
    value.unwrap_or_else(|| panic!("a value was missing"))
}

/// Knows one secret, wherever it stands, and whatever a key block holds.
pub(super) struct StandIn;

pub(super) const SECRET: &str = "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";

impl Mask for StandIn {
    fn mask(&self, text: &str) -> String {
        let mut text = text.replace(SECRET, "[MASKED]");
        while let Some(start) = text.find("-----BEGIN RSA PRIVATE KEY-----") {
            let end = text[start..]
                .find("-----END RSA PRIVATE KEY-----")
                .map_or(text.len(), |end| start + end + 29);
            text.replace_range(start..end, "[KEY]");
        }
        text
    }
}

#[derive(Default)]
pub(super) struct Kept {
    pub begun: Vec<(TerminalUid, Record, u64)>,
    pub lines: Vec<(Voice, Line)>,
    pub facts: Vec<Fact>,
    pub forgotten: Vec<TerminalUid>,
    pub records: Vec<Record>,
    /// Refuse to keep, as a full disk does.
    pub full: bool,
    /// A directory of which nothing is wanted.
    pub unwanted: Option<String>,
    /// The directories that were asked about.
    pub asked: Vec<Option<String>>,
}

impl Kept {
    pub(super) fn texts(&self, voice: Voice) -> Vec<&str> {
        self.lines
            .iter()
            .filter(|(by, _)| *by == voice)
            .map(|(_, line)| line.text.as_str())
            .collect()
    }

    pub(super) fn kinds(&self) -> Vec<&FactKind> {
        self.facts.iter().map(|fact| &fact.kind).collect()
    }

    /// Where something is missing, and how much.
    pub(super) fn unread(&self) -> Vec<(u64, Option<u64>)> {
        let unread = self.facts.iter().filter_map(|fact| match fact.kind {
            FactKind::Unread { bytes } => Some((fact.place.seq, bytes)),
            _ => None,
        });
        unread.collect()
    }

    /// Everything that was received, to look for what must not be there.
    pub(super) fn everything(&self) -> String {
        format!(
            "{:?}{:?}{:?}{:?}",
            self.begun, self.lines, self.facts, self.records
        )
    }
}

impl Sink for Kept {
    fn wants(&mut self, _record: &Record, directory: Option<&str>) -> bool {
        self.asked.push(directory.map(str::to_owned));
        self.unwanted.as_ref().is_none_or(|unwanted| {
            directory.is_some_and(|directory| !directory.starts_with(unwanted.as_str()))
        })
    }

    fn begin(&mut self, uid: TerminalUid, record: &Record, from: u64) {
        self.begun.push((uid, record.clone(), from));
        self.lines
            .retain(|(_, line)| line.place.uid != uid || line.place.seq < from);
        self.facts
            .retain(|fact| fact.place.uid != uid || fact.place.seq < from);
    }

    fn record(&mut self, _uid: TerminalUid, record: &Record) {
        self.records.push(record.clone());
    }

    fn line(&mut self, voice: Voice, line: Line) {
        self.lines.push((voice, line));
    }

    fn fact(&mut self, fact: Fact) {
        self.facts.push(fact);
    }

    fn forget(&mut self, uid: TerminalUid) {
        self.forgotten.push(uid);
        self.lines.retain(|(_, line)| line.place.uid != uid);
        self.facts.retain(|fact| fact.place.uid != uid);
    }

    fn keep(&mut self) -> std::io::Result<()> {
        if self.full {
            return Err(std::io::ErrorKind::StorageFull.into());
        }
        Ok(())
    }
}

/// A home directory with records in it.
pub(super) struct Home {
    dir: tempfile::TempDir,
}

pub(super) const SESSION: &str = "-work/11111111-2222-3333-4444-555555555555";
pub(super) const THREAD: &str = "0199a213-81c0-7800-8aa1-bbab2a035a53";

impl Home {
    pub(super) fn new() -> Self {
        Self {
            dir: ok(tempfile::tempdir()),
        }
    }

    pub(super) fn path(&self) -> &Path {
        self.dir.path()
    }

    pub(super) fn state(&self) -> PathBuf {
        self.path().join("state/records")
    }

    /// Below `~/.claude/projects`.
    pub(super) fn claude(&self, path: &str) -> PathBuf {
        self.path().join(".claude/projects").join(path)
    }

    pub(super) fn codex(&self, path: &str) -> PathBuf {
        self.path().join(".codex").join(path)
    }

    /// Writes a file that was last changed long ago.
    pub(super) fn write(&self, path: &Path, content: impl AsRef<[u8]>) {
        ok(fs::create_dir_all(some(path.parent())));
        ok(fs::write(path, content));
        age(path);
    }

    pub(super) fn append(&self, path: &Path, content: &str) {
        let mut file = ok(fs::OpenOptions::new().append(true).open(path));
        ok(std::io::Write::write_all(&mut file, content.as_bytes()));
        age(path);
    }

    pub(super) fn importer(&self) -> Importer {
        ok(Importer::open(
            HostId([7; 16]),
            Roots::of_home(self.path(), None),
            &self.state(),
        ))
    }

    /// One pass of an importer that knows only what is on the disk.
    pub(super) fn pass(&self, sink: &mut Kept) -> Pass {
        ok(self.importer().pass(&StandIn, sink, whole()))
    }
}

pub(super) fn whole() -> Pace {
    Pace {
        bytes: u64::MAX,
        rest: 0.0,
    }
}

fn age(path: &Path) {
    dated(path, SystemTime::now() - Duration::from_secs(60));
}

pub(super) fn dated(path: &Path, changed: SystemTime) {
    let file = ok(fs::File::options().append(true).open(path));
    ok(file.set_modified(changed));
}

/// A line of a Claude Code record.
pub(super) fn claude_row(kind: &str, second: u32, rest: serde_json::Value) -> String {
    let mut row = serde_json::json!({
        "type": kind,
        "timestamp": format!("2026-12-20T10:00:{second:02}.500Z"),
        "cwd": "/work", "gitBranch": "main", "version": "2.1.358",
        "sessionId": "11111111-2222-3333-4444-555555555555",
    });
    if let (Some(row), Some(rest)) = (row.as_object_mut(), rest.as_object()) {
        row.extend(rest.clone());
    }
    format!("{row}\n")
}

pub(super) fn typed(second: u32, text: &str) -> String {
    let message = serde_json::json!({ "message": { "role": "user", "content": text } });
    claude_row("user", second, message)
}

pub(super) fn answer(second: u32, stop: Option<&str>, blocks: serde_json::Value) -> String {
    let id = format!("msg_{second}");
    let message = serde_json::json!({
        "message": { "id": id, "role": "assistant", "stop_reason": stop, "content": blocks }
    });
    claude_row("assistant", second, message)
}

pub(super) fn run(second: u32, id: &str, command: &str) -> String {
    let input = serde_json::json!({ "command": command, "description": "Do it" });
    let block =
        serde_json::json!([{ "type": "tool_use", "id": id, "name": "Bash", "input": input }]);
    answer(second, Some("tool_use"), block)
}

pub(super) fn result(second: u32, id: &str, is_error: bool, content: &str) -> String {
    let block = serde_json::json!([{
        "type": "tool_result", "tool_use_id": id, "is_error": is_error, "content": content,
    }]);
    let message = serde_json::json!({ "message": { "role": "user", "content": block } });
    claude_row("user", second, message)
}

/// A line of a Codex rollout.
pub(super) fn codex_row(kind: &str, second: u32, payload: serde_json::Value) -> String {
    let row = serde_json::json!({
        "timestamp": format!("2026-12-21T10:00:{second:02}.250Z"),
        "type": kind, "payload": payload,
    });
    format!("{row}\n")
}

pub(super) fn codex_header() -> String {
    let payload = serde_json::json!({
        "id": THREAD, "cwd": "/work", "source": "cli", "cli_version": "0.162.1",
        "git": { "branch": "main" },
    });
    codex_row("session_meta", 0, payload)
}

pub(super) fn rollout(folder: &str) -> String {
    format!("{folder}/rollout-2026-12-21T10-00-00-{THREAD}.jsonl")
}
