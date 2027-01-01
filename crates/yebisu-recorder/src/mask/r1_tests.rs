//! The conformance corpus of session search, through the wrapper: r1 must find
//! the same values here as in the service.

use super::*;
use crate::mask::{Rules, tests::rules};
use std::{
    fs,
    path::{Path, PathBuf},
};

const CORPUS: &str = "vendor/memory-mcp/conformance/session_redact_r1.jsonl";
/// As in Cargo.toml.
const REVISION: &str = "2b84f2a";

/// The checkout that cargo made of the pinned git dependency.
fn corpus() -> Option<PathBuf> {
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".cargo")))?;
    let checkouts = fs::read_dir(home.join("git/checkouts")).ok()?;
    checkouts
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("session-search-")
        })
        .map(|entry| entry.path().join(REVISION).join(CORPUS))
        .find(|path| path.is_file())
}

/// The text with every value replaced as r1 does, but for the tags.
fn replaced(text: &str, found: Vec<(Range<usize>, usize)>) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (range, rule) in found {
        out.push_str(&text[at..range.start]);
        let kind = RULES.get(rule).map_or("oversize", |rule| rule.kind);
        out.push_str(&format!("[REDACTED:{kind}]"));
        at = range.end;
    }
    out + &text[at..]
}

fn without_tags(text: &str) -> String {
    let tag =
        Regex::new(r"(\[REDACTED:[a-z0-9-]+):[0-9a-f]{8}\]").unwrap_or_else(|e| panic!("{e}"));
    tag.replace_all(text, "$1]").into_owned()
}

/// `{"$repeat": [text, count]}` stands for a long text.
fn text_of(value: &serde_json::Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_owned());
    }
    let parts = value.get("$repeat")?.as_array()?;
    let count = usize::try_from(parts.get(1)?.as_u64()?).ok()?;
    Some(parts.first()?.as_str()?.repeat(count))
}

#[test]
fn finds_what_session_search_finds() {
    let Some(path) = corpus() else {
        eprintln!("skipped: the conformance corpus is not in cargo's checkouts");
        return;
    };
    let rules: std::sync::Arc<Rules> = rules();
    let redactor = Redactor::new();
    let corpus = fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
    let mut lines = corpus.lines().map(|line| {
        serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|e| panic!("{e}"))
    });
    let header = lines.next().unwrap_or_default();
    assert_eq!(header["source_blob"], ccs_redact::REDACT_SOURCE_BLOB);
    let (mut checked, mut wrong) = (0, Vec::new());
    // Without optimisation all of them take a minute.
    let every = if cfg!(debug_assertions) { 31 } else { 1 };
    for vector in lines
        .filter(|vector| vector["op"] == "redact_text")
        .step_by(every)
    {
        let own_key = vector.get("hmac_key_hex").is_some();
        let capped = vector.get("kwargs").is_some();
        let expected = vector.get("rust_expect").unwrap_or(&vector["expect"]);
        let (Some(input), Some(output)) = (text_of(&vector["input"]), text_of(&expected["output"]))
        else {
            continue;
        };
        if own_key || capped {
            continue;
        }
        checked += 1;
        let mut found = Vec::new();
        let all = (1 << RULES.len()) - 1;
        spans(&redactor, &input, all, &mut found).unwrap_or_else(|e| panic!("{e}"));
        let shorter = rules.r1_spans(&input) == found;
        let same = without_tags(&replaced(&input, found)) == without_tags(&output);
        let whole = rules.redact(&input).unwrap_or_else(|e| panic!("{e}")) == output;
        if !same || !whole || !shorter {
            wrong.push(format!(
                "{} {same} {whole} {shorter} {input:?}",
                vector["id"]
            ));
        }
    }
    assert!(checked > 30_000 / every, "only {checked} vectors");
    assert!(
        wrong.is_empty(),
        "{} of {checked} differ: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(20)]
    );
    eprintln!("{checked} vectors agree");
}
