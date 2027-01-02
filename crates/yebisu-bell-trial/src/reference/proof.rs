//! Looks into Claude Code's transcript for the one who decided a call.

use std::path::Path;

use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Nothing,
    /// It runs, but nothing says yet who allowed it.
    Started,
    Hook,
    Terminal,
}

/// The files of a trial are short; a real program would read only what is new.
pub async fn look(transcript: &Path, call: &str) -> Seen {
    let text = tokio::fs::read_to_string(transcript)
        .await
        .unwrap_or_default();
    let mut seen = Seen::Nothing;
    for line in text.lines().filter(|line| line.contains(call)) {
        let Ok(line) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if line["type"] == "call-started" && line["toolUseId"] == call {
            seen = Seen::Started;
        }
        let results = line["message"]["content"].as_array();
        let is_result = results
            .into_iter()
            .flatten()
            .any(|part| part["type"] == "tool_result" && part["tool_use_id"] == call);
        if is_result {
            return if line["permissionDecision"]["source"] == "hook" {
                Seen::Hook
            } else {
                Seen::Terminal
            };
        }
    }
    seen
}
