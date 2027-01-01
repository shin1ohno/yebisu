//! Reads the files again, for the tests here, of the settings and of the lab.
#![allow(dead_code, reason = "a laboratory without tests reads none")]
use super::writer;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Every word a file may hold beside the names of controls.
const WORDS: [&str; 26] = [
    "allow",
    "as-before",
    "asks",
    "begin",
    "choose",
    "device",
    "end",
    "front",
    "full",
    "hardware",
    "hidden",
    "key",
    "lost",
    "new",
    "question",
    "screen",
    "scroll",
    "sent",
    "shows",
    "software",
    "stops",
    "tap",
    "unknown",
    "write",
    "on",
    "off",
];

/// An empty folder of this test's own.
pub(crate) fn directory(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

/// Everything that is written in `folder`.
pub(crate) fn text(folder: &Path) -> String {
    let files = writer::files(folder);
    let text = files.iter().map(std::fs::read_to_string);
    text.collect::<Result<_, _>>()
        .unwrap_or_else(|e| panic!("{e}"))
}

/// The lines of every file in `folder`, once the worker has written what it
/// was given: a file that ended says so.
pub(crate) fn lines(folder: &Path) -> Vec<Value> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let text = text(folder);
        let line =
            |line: &str| serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}"));
        let lines: Vec<Value> = text.lines().map(line).collect();
        let over = lines
            .last()
            .is_some_and(|line| line["e"] == "end" || line["e"] == "full");
        if over || Instant::now() > until {
            return lines;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether the app's sources have this name of a control as a constant.
fn is_control(word: &str) -> bool {
    let mut names = include_str!("../qa_ax_ids.rs")
        .split('"')
        .chain(include_str!("places.rs").split('"'));
    names.any(|name| name.strip_prefix("qa.").unwrap_or(name) == word)
}

/// Panics at a word that is not this program's own.
pub(crate) fn only_own_words(line: &Value) {
    let fields = line.as_object().unwrap_or_else(|| panic!("{line}"));
    for (name, value) in fields {
        match value {
            Value::String(word) if name == "on" => assert!(is_control(word), "{line}"),
            Value::String(word) => assert!(WORDS.contains(&word.as_str()), "{line}"),
            Value::Number(number) => assert!(number.is_i64() || number.is_u64(), "{line}"),
            Value::Bool(_) | Value::Null => {}
            Value::Array(_) | Value::Object(_) => panic!("{line}"),
        }
    }
}
