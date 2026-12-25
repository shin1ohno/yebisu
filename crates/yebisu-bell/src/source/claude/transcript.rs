//! What the session's transcript says about one tool call.
//!
//! This is the only place where Claude Code names who decided a question, and
//! how: a `hook_permission_decision` record, and `permissionDecision` in the
//! result (both correct in 1,020 of 1,020 measured races). `call-started`
//! appears within about 10 ms of a "yes", from wherever it came, and does not
//! say from where; the other records follow when the call has ended.
//!
//! The format is not documented. Every line that does not look as expected is
//! skipped, and what cannot be attributed to this one call proves nothing.

use serde_json::Value;
use std::{
    io::{Read as _, Seek as _, SeekFrom},
    path::PathBuf,
    time::{Duration, Instant},
};

/// The end of the file that is searched for the call when a question arrives.
const TAIL: u64 = 8 * 1024 * 1024;
/// New bytes taken in one look; the rest waits for the next one.
const NEW: u64 = 16 * 1024 * 1024;
/// How long the agent may take to write a call down after it has started the
/// hook that asks about it: at most 116 ms in 234 questions on a busy machine.
pub const WRITTEN: Duration = Duration::from_secs(1);
/// Every record of interest contains one of these.
const WORDS: [&str; 4] = [
    "\"tool_use\"",
    "\"call-started\"",
    "\"hook_permission_decision\"",
    "\"tool_result\"",
];

/// Who settled a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// A hook. The record does not say whose, but what it decided.
    Hook { allowed: bool },
    /// A key at the terminal, a rule, or anything else that is not a hook.
    Other,
}

/// A call that can be the question's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub id: String,
    /// Its input is the question's, not only its tool.
    same: bool,
    pub seen: Seen,
}

/// What the transcript knows about a call by now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub started: bool,
    /// It has a result, whether or not that names who decided.
    pub ended: bool,
    pub by: Option<By>,
}

impl Seen {
    /// Whether nobody is being asked about this call any more.
    pub fn settled(&self) -> bool {
        self.started || self.ended || self.by.is_some()
    }
}

#[derive(Debug)]
pub struct Transcript {
    path: PathBuf,
    tool: String,
    input: Value,
    /// When the question arrived.
    asked: Instant,
    /// Read up to here; `None` before the first look.
    at: Option<u64>,
    /// The start of a line whose end is not written yet.
    rest: Vec<u8>,
    calls: Vec<Call>,
    /// The question's call is one of [`Self::calls`], and no later one is.
    complete: bool,
    past: bool,
}

/// Whether the model's `asked` input is what the hook calls `shown`: Claude
/// Code adds the defaults that the model left out.
fn same(tool: &str, asked: &Value, shown: &Value) -> bool {
    match (asked, shown) {
        // The plan is added from its file.
        _ if tool == "ExitPlanMode" => true,
        (Value::Object(asked), Value::Object(shown)) => asked
            .iter()
            .all(|(name, value)| shown.get(name) == Some(value)),
        _ => asked == shown,
    }
}

/// The two records use different words. An unknown one proves nothing.
fn by_hook(decision: &Value) -> Option<By> {
    let allowed = match decision.as_str()? {
        "allow" | "accept" => true,
        "deny" | "reject" => false,
        _ => return None,
    };
    Some(By::Hook { allowed })
}

impl Transcript {
    /// `path` is the session's transcript; a subagent has one of its own.
    /// `asked` is when the question about this call arrived.
    pub fn new(
        path: PathBuf,
        subagent: Option<&str>,
        tool: String,
        input: Value,
        asked: Instant,
    ) -> Self {
        let path = match subagent {
            Some(agent) => path
                .with_extension("")
                .join("subagents")
                .join(format!("agent-{agent}.jsonl")),
            None => path,
        };
        Self {
            path,
            tool,
            input,
            asked,
            at: None,
            rest: Vec::new(),
            calls: Vec::new(),
            complete: false,
            past: false,
        }
    }

    /// Reads what is new and returns the calls that can be the question's:
    /// several when equal calls are open at once, none when it is not known.
    /// `others` are known to belong to other questions. Blocks on the disk.
    ///
    /// What was settled before the first look belongs to earlier questions.
    pub fn look(&mut self, others: &[String]) -> Vec<Call> {
        let written = self.is_written();
        let first = self.at.is_none();
        if let Some(new) = self.new_bytes() {
            self.take(&new);
        }
        if first && self.at.is_some() {
            let same = |calls: &[Call]| calls.iter().any(|call| call.same);
            let before = same(&self.calls);
            self.calls.retain(|call| !call.seen.settled());
            self.past = before && !same(&self.calls);
        }
        let open: Vec<&Call> = self
            .calls
            .iter()
            .filter(|call| !others.contains(&call.id))
            .collect();
        let candidates: Vec<Call> = if self.complete {
            open.into_iter().cloned().collect()
        } else if self.calls.iter().any(|call| call.same) {
            open.into_iter().filter(|call| call.same).cloned().collect()
        } else {
            // Only one call of this tool is open, whatever its input became.
            match open.as_slice() {
                [call] if written => vec![(*call).clone()],
                _ => Vec::new(),
            }
        };
        if written && !self.complete && !candidates.is_empty() {
            self.complete = true;
            self.calls.clone_from(&candidates);
        }
        candidates
    }

    /// Whether the agent has had the time to write the question's call down.
    /// Before that, an equal call in here can be another question's.
    pub fn is_written(&self) -> bool {
        self.asked.elapsed() >= WRITTEN
    }

    /// Whether every call like this one was settled before the first look. A
    /// question that was found late is over then.
    pub fn is_past(&self) -> bool {
        self.past
    }

    fn new_bytes(&mut self) -> Option<Vec<u8>> {
        // A pipe in its place would block for ever.
        let length = std::fs::symlink_metadata(&self.path)
            .ok()
            .filter(std::fs::Metadata::is_file)?
            .len();
        let from = match self.at {
            None => {
                // The first line of a cut file is a part of one; it will not parse.
                length.saturating_sub(TAIL)
            }
            Some(at) if at == length => return None,
            Some(at) if at < length => at,
            // Rewritten: nothing in it can be placed any more.
            Some(_) => {
                self.at = Some(length);
                self.rest.clear();
                self.calls.clear();
                return None;
            }
        };
        let mut file = std::fs::File::open(&self.path).ok()?;
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut bytes = Vec::new();
        let read = file.take(NEW).read_to_end(&mut bytes).ok()?;
        self.at = Some(from + read as u64);
        Some(bytes)
    }

    fn take(&mut self, new: &[u8]) {
        let mut bytes = std::mem::take(&mut self.rest);
        bytes.extend_from_slice(new);
        let end = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        let rest = bytes.split_off(end);
        // A line longer than one look is skipped rather than collected.
        if rest.len() as u64 <= NEW {
            self.rest = rest;
        }
        for line in bytes.split(|byte| *byte == b'\n') {
            let Ok(line) = std::str::from_utf8(line) else {
                continue;
            };
            if WORDS.iter().any(|word| line.contains(word))
                && let Ok(line) = serde_json::from_str::<Value>(line)
            {
                self.line(&line);
            }
        }
    }

    fn line(&mut self, line: &Value) {
        let word = |value: &Value| value.as_str().map(str::to_owned);
        match line["type"].as_str() {
            Some("assistant") if !self.complete => {
                let blocks = line["message"]["content"].as_array().into_iter().flatten();
                for block in blocks.filter(|block| block["type"] == "tool_use") {
                    if block["name"] != self.tool.as_str() {
                        continue;
                    }
                    let Some(id) = word(&block["id"]) else {
                        continue;
                    };
                    if self.calls.iter().all(|call| call.id != id) {
                        self.calls.push(Call {
                            id,
                            same: same(&self.tool, &block["input"], &self.input),
                            seen: Seen::default(),
                        });
                    }
                }
            }
            Some("call-started") => {
                if let Some(call) = self.call(&line["toolUseId"]) {
                    call.seen.started = true;
                }
            }
            Some("attachment") => {
                let attachment = &line["attachment"];
                if attachment["type"] == "hook_permission_decision"
                    && let Some(by) = by_hook(&attachment["decision"])
                    && let Some(call) = self.call(&attachment["toolUseID"])
                {
                    call.seen.by = Some(by);
                }
            }
            Some("user") => {
                let results = line["message"]["content"].as_array().into_iter().flatten();
                let decided = &line["permissionDecision"];
                let by = match decided["source"].as_str() {
                    Some("hook") => by_hook(&decided["decision"]),
                    Some(_) => Some(By::Other),
                    None => (line["toolDenialByPerson"] == true).then_some(By::Other),
                };
                for result in results {
                    if let Some(call) = self.call(&result["tool_use_id"]) {
                        call.seen.ended = true;
                        call.seen.by = call.seen.by.or(by);
                    }
                }
            }
            _ => {}
        }
    }

    fn call(&mut self, id: &Value) -> Option<&mut Call> {
        let id = id.as_str()?;
        self.calls.iter_mut().find(|call| call.id == id)
    }
}
