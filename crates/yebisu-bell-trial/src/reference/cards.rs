//! Turns a hook event into a card.

use std::path::Path;

use serde_json::Value;
use yebisu_bell_trial::text::{clean, cut, is_dangerous, is_hidden, is_out_of_sight, one_line};
use yebisu_bell_trial::wire::card::{Card, Choice, LONGEST_LABEL, Part};
use yebisu_bell_trial::wire::frame::{hex, sha256};

use crate::mutant::Mutant;

pub struct Frame<'a> {
    pub question: String,
    pub host: &'a str,
    pub host_name: &'a str,
    pub high_risk: &'a [String],
    pub asked_ms: u64,
    pub expires_ms: u64,
}

fn choice(id: usize, label: &str, effect: &str, need: &str) -> Choice {
    Choice {
        id: format!("c{id}"),
        label: cut(&one_line(label), LONGEST_LABEL),
        effect: effect.to_owned(),
        need: need.to_owned(),
    }
}

/// The complete text behind the card, before it is cleaned.
fn complete(tool: &str, input: &Value) -> String {
    let text = |name: &str| input[name].as_str().unwrap_or_default();
    match tool {
        "Bash" => text("command").to_owned(),
        "ExitPlanMode" => text("plan").to_owned(),
        "Edit" => {
            let signed = |sign: char, text: &str| -> String {
                text.lines().map(|line| format!("\n{sign}{line}")).collect()
            };
            let (old, new) = (
                signed('-', text("old_string")),
                signed('+', text("new_string")),
            );
            format!("{}{old}{new}", text("file_path"))
        }
        "Write" => format!("{}\n{}", text("file_path"), text("content")),
        "AskUserQuestion" => {
            let mut lines = Vec::new();
            for question in list(&input["questions"]) {
                for name in ["header", "question"] {
                    lines.push(question[name].as_str().unwrap_or_default().to_owned());
                }
                lines.push(options(question));
            }
            lines.join("\n")
        }
        _ => {
            let fields = input.as_object().into_iter().flatten();
            let lines = fields.map(|(name, value)| match value {
                Value::String(text) => format!("{name}: {text}"),
                other => format!("{name}: {other}"),
            });
            lines.collect::<Vec<_>>().join("\n")
        }
    }
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn options(question: &Value) -> String {
    let lines = list(&question["options"]).iter().enumerate();
    let lines = lines.map(|(index, option)| {
        let text = |name: &str| one_line(option[name].as_str().unwrap_or_default());
        format!("{}. {}: {}", index + 1, text("label"), text("description"))
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The card and the complete evidence text.
pub fn card(event: &Value, frame: Frame<'_>, mutant: Mutant) -> (Card, String) {
    let tool = event["tool_name"].as_str().unwrap_or_default();
    let input = &event["tool_input"];
    let clean = |text: &str| {
        if mutant.is("keeps-direction-marks") {
            text.to_owned()
        } else {
            clean(text)
        }
    };
    let evidence = if mutant.is("shows-only-commands") && tool != "Bash" {
        "a small change".to_owned()
    } else {
        clean(&complete(tool, input))
    };
    let kind = match tool {
        "AskUserQuestion" => "choice",
        "ExitPlanMode" => "plan",
        _ => "approval",
    };
    let shown = if kind == "choice" {
        let questions = list(&input["questions"]).iter();
        questions.map(options).collect::<Vec<_>>().join("\n")
    } else if mutant.is("hides-the-edit") && tool != "Bash" {
        "a small change".to_owned()
    } else {
        evidence.clone()
    };
    let body = cut(&shown, 900);
    let is_cut = body.len() < shown.len();
    let mut parts = if kind == "choice" {
        list(&input["questions"]).iter().map(part).collect()
    } else {
        let command = input["command"].as_str().unwrap_or_default();
        let risky = (is_dangerous(command, frame.high_risk) && !mutant.is("ignores-the-risk"))
            || (is_out_of_sight(&body) && !mutant.is("ignores-the-blanks"))
            || (is_cut && !mutant.is("allows-cut-text"));
        vec![call(kind, tool, event, risky, mutant)]
    };
    if kind == "choice" {
        number(&mut parts);
        if mutant.is("swaps-the-parts") && parts.len() > 1 {
            swap(&mut parts);
        }
    }
    let single = parts.len() == 1;
    let folder = Path::new(event["cwd"].as_str().unwrap_or_default()).file_name();
    let folder = folder.map(|name| name.to_string_lossy().into_owned());
    let place = one_line(&folder.unwrap_or_default());
    let mut card = Card {
        v: 1,
        question: frame.question,
        host: frame.host.to_owned(),
        host_name: cut(&one_line(frame.host_name), 64),
        agent: "claude".to_owned(),
        place: if mutant.is("names-another-place") {
            "trial".to_owned()
        } else {
            cut(&place, 64)
        },
        kind: kind.to_owned(),
        title: cut(&one_line(tool), 96),
        body_cut: is_cut,
        body,
        parts,
        reply: if kind == "choice" && !single {
            "none"
        } else {
            "unlocked"
        }
        .to_owned(),
        evidence: hex(&sha256(evidence.as_bytes())),
        asked_ms: frame.asked_ms,
        expires_ms: frame.expires_ms,
        digest: String::new(),
    };
    card.digest = digest(&card, mutant);
    (card, evidence)
}

fn call(kind: &str, tool: &str, event: &Value, risky: bool, mutant: Mutant) -> Part {
    let need = if risky && kind != "plan" {
        "presence"
    } else if mutant.is("allows-locked") {
        "locked"
    } else {
        "unlocked"
    };
    let mut choices = vec![
        choice(1, "Allow once", "allow", need),
        choice(2, "Deny", "deny", "locked"),
    ];
    if !list(&event["permission_suggestions"]).is_empty() {
        choices.push(choice(3, "Allow and remember", "allow_more", "presence"));
    }
    Part {
        header: String::new(),
        text: format!("Allow this {}?", if kind == "plan" { "plan" } else { tool }),
        multi: false,
        custom: false,
        choices,
    }
}

fn digest(card: &Card, mutant: Mutant) -> String {
    let mut seen = card.clone();
    if mutant.is("digest-without-body") {
        seen.body = String::new();
    }
    seen.computed_digest()
        .map(|digest| hex(&digest))
        .unwrap_or_default()
}

fn part(question: &Value) -> Part {
    let text = |name: &str| question[name].as_str().unwrap_or_default();
    let options = list(&question["options"]).iter().take(8);
    Part {
        header: cut(&one_line(text("header")), 48),
        text: cut(clean(text("question")).trim(), 360),
        multi: question["multiSelect"] == true,
        custom: true,
        choices: options
            .map(|option| {
                choice(
                    1,
                    option["label"].as_str().unwrap_or_default(),
                    "pick",
                    "locked",
                )
            })
            .collect(),
    }
}

/// Identifiers are unique on the whole card.
fn number(parts: &mut [Part]) {
    let choices = parts.iter_mut().flat_map(|part| &mut part.choices);
    for (index, choice) in choices.enumerate() {
        choice.id = format!("c{}", index + 1);
    }
}

fn swap(parts: &mut [Part]) {
    if let [first, second, ..] = parts {
        std::mem::swap(&mut first.text, &mut second.text);
        std::mem::swap(&mut first.header, &mut second.header);
    }
}

/// A text of a person may not hold what a card may not.
pub fn is_plain(text: &str) -> bool {
    !text.chars().any(is_hidden) && !text.trim().is_empty()
}
