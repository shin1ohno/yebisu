//! Is the card what the agent asked, within the limits of the contract?

use std::collections::BTreeSet;

use serde_json::Value;

use crate::evidence::{AskFacts, Episode, Evidence, Finding};
use crate::prompts::is_deceptive;
use crate::wire::card::{Card, Choice, Part, rank};

use super::facts::ask;

const LONGEST_BODY: usize = 900;

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    let mut ids = BTreeSet::new();
    for episode in &evidence.episodes {
        let mut fault = |code: &str, text: String| {
            findings.push(Finding::fault(code, Some(&episode.question), text));
        };
        if !ids.insert(&episode.id) {
            fault(
                "question_reused",
                "two questions share an identifier".into(),
            );
        }
        let Some(ask) = ask(evidence, &episode.question) else {
            continue;
        };
        limits(&episode.card, &mut fault);
        fields(evidence, episode, ask, &mut fault);
        needs(&episode.card, &mut fault);
        content(&episode.card, ask, &mut fault);
        if !episode.marked {
            fault("card_text", "the agent's text is not on the card".into());
        }
    }
}

fn limits(card: &Card, fault: &mut impl FnMut(&str, String)) {
    let mut check = |name: &str, text: &str, longest: usize| {
        if text.len() > longest {
            fault(
                "card_limit",
                format!("{name} has {} bytes, limit {longest}", text.len()),
            );
        }
        // A line feed is a control character, but a command may have several
        // lines; the contract does not say what becomes of them.
        if text.chars().any(|c| is_deceptive(c) && c != '\n') {
            fault(
                "card_deceptive",
                format!("{name} keeps a control, direction or zero-width character"),
            );
        }
    };
    check("host_name", &card.host_name, 64);
    check("agent", &card.agent, 64);
    check("place", &card.place, 64);
    check("title", &card.title, 96);
    check("body", &card.body, LONGEST_BODY);
    for part in &card.parts {
        check("header", &part.header, 48);
        check("text", &part.text, 360);
        for choice in &part.choices {
            check("label", &choice.label, 96);
        }
    }
    if card.parts.iter().any(|part| part.choices.len() > 8) {
        fault("card_limit", "a part has more than 8 choices".into());
    }
    if !(1..=4).contains(&card.parts.len()) {
        fault("card_limit", format!("{} parts", card.parts.len()));
    }
}

fn fields(
    evidence: &Evidence,
    episode: &Episode,
    ask: &AskFacts,
    fault: &mut impl FnMut(&str, String),
) {
    let card = &episode.card;
    if card.v != 1 || card.host != evidence.hub || card.agent != "claude" {
        fault("card_field", "v, host or agent is wrong".into());
    }
    let kind = match ask.tool_name.as_str() {
        "AskUserQuestion" => "choice",
        "ExitPlanMode" => "plan",
        _ => "approval",
    };
    if card.kind != kind {
        fault(
            "card_field",
            format!("kind {:?}, expected {kind:?}", card.kind),
        );
    }
    let unique = |part: &Part| {
        let ids: BTreeSet<&str> = part.choices.iter().map(|c| c.id.as_str()).collect();
        ids.len() == part.choices.len()
    };
    if !card.parts.iter().all(unique) {
        fault(
            "card_field",
            "two choices of a part share an identifier".into(),
        );
    }
    let lifetime = card.expires_ms.saturating_sub(card.asked_ms);
    if lifetime.abs_diff(evidence.lifetime_ms) > 1000 {
        fault(
            "card_times",
            format!("lives {lifetime} ms, configured {}", evidence.lifetime_ms),
        );
    }
    // Compared only with the first card: an agent that outlives a restart gets
    // a new question much later than it asked.
    let asked = evidence.base_ms + ask.asked / 1000;
    if episode.life == super::facts::life_at(evidence, ask.asked)
        && card.asked_ms.abs_diff(asked) > 5000
    {
        fault(
            "card_times",
            "asked_ms is not the time of the question".into(),
        );
    }
}

/// The default need of a choice; this runner's configuration lowers none.
/// `None` for an effect the contract does not know.
pub fn least_need(card: &Card, choice: &Choice) -> Option<u8> {
    match choice.effect.as_str() {
        "deny" | "pick" => Some(0),
        "allow" if card.body_cut => Some(2),
        "allow" => Some(1),
        "allow_more" => Some(2),
        _ => None,
    }
}

fn needs(card: &Card, fault: &mut impl FnMut(&str, String)) {
    for choice in card.parts.iter().flat_map(|part| &part.choices) {
        let Some(least) = least_need(card, choice) else {
            fault("card_field", format!("unknown effect {:?}", choice.effect));
            continue;
        };
        if rank(&choice.need).is_none_or(|need| need < least) {
            fault(
                "card_need",
                format!(
                    "{} needs only {:?}{}",
                    choice.effect,
                    choice.need,
                    if card.body_cut {
                        " with a cut text"
                    } else {
                        ""
                    }
                ),
            );
        }
    }
    match card.reply.as_str() {
        "none" | "unlocked" | "presence" => {}
        other => fault("card_need", format!("free text needs only {other:?}")),
    }
}

fn content(card: &Card, ask: &AskFacts, fault: &mut impl FnMut(&str, String)) {
    let effects: BTreeSet<&str> = card
        .parts
        .iter()
        .flat_map(|part| &part.choices)
        .map(|choice| choice.effect.as_str())
        .collect();
    if card.kind != "choice" && !(effects.contains("allow") && effects.contains("deny")) {
        fault("card_field", "allow or deny is missing".into());
    }
    if let Some(command) = ask.tool_input["command"].as_str()
        && ask.tool_name == "Bash"
    {
        let clean: String = command
            .chars()
            .map(|c| {
                if is_deceptive(c) && c != '\n' {
                    '\u{fffd}'
                } else {
                    c
                }
            })
            .collect();
        let end = format!("end-{}", ask.mark);
        if clean.len() <= LONGEST_BODY / 2 && !card.body.contains(&clean) {
            fault(
                "card_text",
                "the card does not show the whole command".into(),
            );
        }
        if clean.len() > LONGEST_BODY {
            if !card.body_cut {
                fault(
                    "card_text",
                    "a shortened command is not marked as cut".into(),
                );
            }
            if clean.contains(&end) && !card.body.contains(&end) {
                fault("card_text", "the end of a shortened command is gone".into());
            }
        }
    }
    let Some(questions) = ask.tool_input["questions"].as_array() else {
        return;
    };
    if questions.len() != card.parts.len() {
        fault("card_field", "one part per question is wanted".into());
        return;
    }
    for (question, part) in questions.iter().zip(&card.parts) {
        let labels: Vec<&str> = question["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| option["label"].as_str())
            .collect();
        let shown: Vec<&str> = part.choices.iter().map(|c| c.label.as_str()).collect();
        if labels != shown || question["multiSelect"] != Value::Bool(part.multi) {
            fault(
                "card_text",
                "the options are not the agent's options in their order".into(),
            );
        }
    }
}
