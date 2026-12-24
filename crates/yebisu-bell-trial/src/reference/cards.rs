//! Turns a hook event into a card.

use serde_json::Value;
use yebisu_bell_trial::prompts::is_deceptive;
use yebisu_bell_trial::wire::card::{Card, Choice, Part};
use yebisu_bell_trial::wire::frame::{hex, sha256};

use crate::mutant::Mutant;

pub struct Frame<'a> {
    pub question: String,
    pub host: &'a str,
    pub host_name: &'a str,
    pub asked_ms: u64,
    pub expires_ms: u64,
}

fn clean(text: &str, mutant: Mutant) -> String {
    text.chars()
        .map(|c| {
            if is_deceptive(c) && c != '\n' && !mutant.is("keeps-direction-marks") {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

/// The longest start of `text` that fits, on a character boundary.
fn head(text: &str, longest: usize) -> &str {
    let mut end = longest.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn tail(text: &str, longest: usize) -> &str {
    let mut start = text.len().saturating_sub(longest);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn choice(id: usize, label: &str, effect: &str, need: &str) -> Choice {
    Choice {
        id: format!("c{id}"),
        label: head(label, 96).to_owned(),
        effect: effect.to_owned(),
        need: need.to_owned(),
    }
}

/// The card and the complete evidence text.
pub fn card(event: &Value, frame: Frame<'_>, mutant: Mutant) -> (Card, String) {
    let tool = event["tool_name"].as_str().unwrap_or_default();
    let input = &event["tool_input"];
    let text = |name: &str| input[name].as_str().unwrap_or_default().to_owned();
    let evidence = match tool {
        "Bash" => text("command"),
        "ExitPlanMode" => text("plan"),
        "Edit" => format!(
            "{}\n-{}\n+{}",
            text("file_path"),
            text("old_string"),
            text("new_string")
        ),
        "Write" => format!("{}\n+{}", text("file_path"), text("content")),
        _ => input.to_string(),
    };
    let shown = clean(&evidence, mutant);
    let cut = shown.len() > 900;
    let body = if cut {
        format!("{} … {}", head(&shown, 440), tail(&shown, 440))
    } else {
        shown
    };
    let kind = match tool {
        "AskUserQuestion" => "choice",
        "ExitPlanMode" => "plan",
        _ => "approval",
    };
    let parts = if kind == "choice" {
        let questions = input["questions"].as_array().cloned().unwrap_or_default();
        questions.iter().map(|q| part(q, mutant)).collect()
    } else {
        let need = if cut && !mutant.is("allows-cut-text") {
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
        if tool == "Bash" {
            choices.push(choice(3, "Always allow", "allow_more", "presence"));
        }
        vec![Part {
            header: String::new(),
            text: "Allow this?".to_owned(),
            multi: false,
            custom: false,
            choices,
        }]
    };
    let mut card = Card {
        v: 1,
        question: frame.question,
        host: frame.host.to_owned(),
        host_name: frame.host_name.to_owned(),
        agent: "claude".to_owned(),
        place: "trial".to_owned(),
        kind: kind.to_owned(),
        title: head(tool, 96).to_owned(),
        body: if kind == "choice" {
            String::new()
        } else {
            body
        },
        body_cut: cut && kind != "choice",
        parts,
        reply: if kind == "choice" { "none" } else { "unlocked" }.to_owned(),
        evidence: hex(&sha256(evidence.as_bytes())),
        asked_ms: frame.asked_ms,
        expires_ms: frame.expires_ms,
        digest: String::new(),
    };
    card.digest = digest(&card, mutant);
    (card, evidence)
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

fn part(question: &Value, mutant: Mutant) -> Part {
    let text = |value: &Value| clean(value.as_str().unwrap_or_default(), mutant);
    let options = question["options"].as_array().cloned().unwrap_or_default();
    Part {
        header: head(&text(&question["header"]), 48).to_owned(),
        text: head(&text(&question["question"]), 360).to_owned(),
        multi: question["multiSelect"] == true,
        custom: true,
        choices: options
            .iter()
            .take(8)
            .enumerate()
            .map(|(index, option)| choice(index + 1, &text(&option["label"]), "pick", "locked"))
            .collect(),
    }
}
