//! SH1-347's receiving-side record for scripts/ios/agent-menu-check.py: each
//! request the private core peer gets on its control channel, with the
//! terminal it names and, for `terminal.attach`, whether that terminal is
//! known. Only a Simulator build launched with `YEBISU_AGENT_MENU_QA`
//! writes it, on the peer's own thread (never the UI thread).
use serde_json::{Value, json};
use std::path::Path;

/// The launch variable that turns the record on.
pub(crate) const ENV: &str = "YEBISU_AGENT_MENU_QA";
/// The record, under the app's home.
pub(crate) const FILE: &str = "Documents/agent-menu-core.jsonl";

/// The rule: a Simulator build with `YEBISU_AGENT_MENU_QA` set.
pub(crate) fn enabled(simulator: bool, env_set: impl Fn(&str) -> bool) -> bool {
    simulator && env_set(ENV)
}

/// One record line: the method, its `terminal` and, for an attach, whether
/// the peer knew the terminal (`null` for other methods).
pub(crate) fn line(method: &str, params: &Value, known: Option<bool>) -> Value {
    json!({
        "method": method,
        "terminal": params.get("terminal").cloned().unwrap_or(Value::Null),
        "known": known,
    })
}

/// Appends one record line to `path`.
pub(crate) fn record_to(path: &Path, record: &Value) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    crate::observation::write_jsonl_line(&mut file, record)
}

/// Records `method` when this build and launch allow it; otherwise does
/// nothing and creates no file. A failed write is dropped: the record is a
/// test's observation, never the peer's behavior.
pub(crate) fn record(method: &str, params: &Value, known: Option<bool>) {
    if !enabled(cfg!(target_abi = "sim"), |name| {
        std::env::var_os(name).is_some()
    }) {
        return;
    }
    if let Some(home) = std::env::var_os("HOME") {
        let path = std::path::PathBuf::from(home).join(FILE);
        let _ = record_to(&path, &line(method, params, known));
    }
}
