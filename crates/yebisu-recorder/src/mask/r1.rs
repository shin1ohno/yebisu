//! `ccs-redact` r1, asked where instead of what: a recording keeps its bytes in
//! place, so it needs the position of every value, and the crate only returns
//! the finished text. The order of the rules, the passes and the exceptions are
//! those of `Redactor::redact_text`; the conformance corpus holds both to the
//! same answers.

use super::{rules::Wants, t1::Shape};
use ccs_redact::{Error, MAX_PASSES, MAX_VALUE_CHARS, Redactor};
use regex::Regex;
use std::ops::Range;

pub(super) struct Rule {
    /// The crate's name for the pattern.
    name: &'static str,
    pub kind: &'static str,
    pub shape: Shape,
    /// Which group is the value.
    group: usize,
    /// Whether the value has to be worth hiding, as for `token=short`.
    tested: bool,
    /// Lower case; without any of them the rule cannot match.
    pub anchors: &'static [&'static str],
}

const LABELS: &[&str] = &[
    "secret",
    "token",
    "passw",
    "api_key",
    "api-key",
    "apikey",
    "credential",
    "private",
];

const fn token(name: &'static str, anchors: &'static [&'static str]) -> Rule {
    Rule {
        name,
        kind: name,
        shape: Shape::Known,
        group: 0,
        tested: false,
        anchors,
    }
}

/// In the order of the original.
pub(super) const RULES: [Rule; 13] = [
    token("private-key", &["-----begin "]),
    token("aws-key", &["akia", "asia"]),
    token(
        "github-token",
        &["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"],
    ),
    token("anthropic-key", &["sk-ant-"]),
    token("openai-key", &["sk-"]),
    token(
        "slack-token",
        &["xoxa-", "xoxb-", "xoxp-", "xoxr-", "xoxs-"],
    ),
    token("google-api-key", &["aiza"]),
    token("gitlab-token", &["glpat-"]),
    token("jwt", &["eyj"]),
    Rule {
        name: "bearer",
        kind: "bearer",
        shape: Shape::Known,
        group: 2,
        tested: false,
        anchors: &["authorization"],
    },
    Rule {
        name: "url-credential",
        kind: "url-credential",
        shape: Shape::Known,
        group: 2,
        tested: false,
        anchors: &["://"],
    },
    Rule {
        name: "cfg-json",
        kind: "config-secret",
        shape: Shape::Labelled,
        group: 2,
        tested: true,
        anchors: LABELS,
    },
    Rule {
        name: "cfg-kv",
        kind: "config-secret",
        shape: Shape::Labelled,
        group: 2,
        tested: true,
        anchors: LABELS,
    },
];

/// Letters that Python's case folding takes for `s`, `k` and `i`. A text with
/// one of them can match without any ASCII anchor.
pub(super) const FOLDED: [&str; 4] = ["\u{17f}", "\u{212a}", "\u{130}", "\u{131}"];

/// What a line needs for the two rules on labels: a label, a sign and eight
/// characters. Programs are full of the words, and r1 looks at each letter.
pub(super) const LABELLED: &str = concat!(
    r"(?i-u:(?:secret|token|passw(?:or)?d|api[_-]?key|credential|private)[a-z0-9_.-]{0,40}",
    r#"["']?[ \t]{0,16}[:=][ \t]{0,16})(?:["']?[^ \t\n"'`,;&]{8}|"(?:[^"\\]|\\.){8})"#,
);

/// The rules of `wants` that can match in `line`, found faster than by asking.
pub(super) fn possible(line: &str, wants: Wants, labelled: &Regex) -> Wants {
    let bit = |name| {
        RULES
            .iter()
            .position(|rule| rule.name == name)
            .map_or(0, |at| 1 << at)
    };
    let mut wants = wants;
    if !line.is_ascii() && FOLDED.iter().any(|letter| line.contains(letter)) {
        return wants;
    }
    let labels = bit("cfg-json") | bit("cfg-kv");
    if wants & labels != 0 && !labelled.is_match(line) {
        wants &= !labels;
    }
    let address = line.find("://").map_or("", |at| &line[at..]);
    if !address.contains('@') {
        wants &= !bit("url-credential");
    }
    wants
}

/// `_is_value_placeholder` and the least length of `session_redact.py`.
fn is_worth_hiding(value: &str) -> bool {
    let is_space = |c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c);
    let shown = value.trim_matches(is_space);
    let start: String = shown.chars().take(3).flat_map(char::to_lowercase).collect();
    value.chars().count() >= 8
        && !start.starts_with("xxx")
        && !["${", "<", "***", "[REDACTED"]
            .iter()
            .any(|sign| shown.starts_with(sign))
}

/// Byte ranges of `piece` for the crate's character ranges.
struct Offsets(Option<Vec<usize>>);

impl Offsets {
    fn new(piece: &str) -> Self {
        Self((!piece.is_ascii()).then(|| {
            let ends = piece.char_indices().map(|(at, _)| at);
            ends.chain([piece.len()]).collect()
        }))
    }

    fn byte(&self, character: i64) -> Option<usize> {
        let character = usize::try_from(character).ok()?;
        match &self.0 {
            None => Some(character),
            Some(offsets) => offsets.get(character).copied(),
        }
    }

    fn range(&self, (from, to): (i64, i64)) -> Option<Range<usize>> {
        Some(self.byte(from)?..self.byte(to)?)
    }
}

/// Where r1 puts placeholders in `text`, in order. `wants` has a bit for each
/// of [`RULES`] that can match at all.
pub(super) fn spans(
    redactor: &Redactor,
    text: &str,
    wants: Wants,
    found: &mut Vec<(Range<usize>, usize)>,
) -> Result<(), Error> {
    if text.len() > MAX_VALUE_CHARS && text.chars().count() > MAX_VALUE_CHARS {
        found.push((0..text.len(), usize::MAX));
        return Ok(());
    }
    // The text between placeholders; r1 never looks across one.
    let mut pieces = Vec::new();
    let mut at = 0;
    if text.contains("[REDACTED:") {
        let offsets = Offsets::new(text);
        for groups in redactor.rule_spans("placeholder", text)? {
            if let Some(range) = groups.first().and_then(|whole| offsets.range(*whole)) {
                pieces.push(at..range.start);
                at = range.end;
            }
        }
    }
    pieces.push(at..text.len());
    for _ in 0..MAX_PASSES {
        let before = found.len();
        for (index, rule) in RULES.iter().enumerate() {
            if wants & (1 << index) == 0 {
                continue;
            }
            let mut left = Vec::with_capacity(pieces.len());
            for piece in pieces {
                apply(redactor, text, piece, index, rule, &mut left, found)?;
            }
            pieces = left;
        }
        if found.len() == before {
            break;
        }
    }
    found.sort_by_key(|(range, _)| range.start);
    Ok(())
}

fn apply(
    redactor: &Redactor,
    text: &str,
    piece: Range<usize>,
    index: usize,
    rule: &Rule,
    left: &mut Vec<Range<usize>>,
    found: &mut Vec<(Range<usize>, usize)>,
) -> Result<(), Error> {
    let Some(inside) = text.get(piece.clone()).filter(|inside| !inside.is_empty()) else {
        return Ok(());
    };
    let matches = redactor.rule_spans(rule.name, inside)?;
    if matches.is_empty() {
        left.push(piece);
        return Ok(());
    }
    let offsets = Offsets::new(inside);
    let mut at = piece.start;
    for groups in matches {
        let value = groups
            .get(rule.group)
            .and_then(|group| offsets.range(*group));
        let Some(value) = value else { continue };
        if rule.tested && !inside.get(value.clone()).is_some_and(is_worth_hiding) {
            continue;
        }
        let value = piece.start + value.start..piece.start + value.end;
        left.push(at..value.start);
        at = value.end;
        found.push((value, index));
    }
    left.push(at..piece.end);
    Ok(())
}

#[cfg(test)]
#[path = "r1_tests.rs"]
mod tests;
