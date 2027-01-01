//! Is the card what the agent asked, within the limits of the contract?

use std::collections::BTreeSet;

use serde_json::Value;

use crate::content;
use crate::evidence::{AskFacts, Episode, Evidence, Finding};
use crate::text::{clean, cut, is_dangerous, is_hidden, is_out_of_sight, one_line, shows};
use crate::wire::card::{Card, Choice, LONGEST_LABEL, Part, rank};
use crate::wire::frame::unhex;

use super::facts::{ask, effects_on, result};

const LONGEST_TITLE: usize = 96;
const LONGEST_BODY: usize = 900;
const LONGEST_HEADER: usize = 48;
const LONGEST_TEXT: usize = 360;
const LONGEST_NAME: usize = 64;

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
        let card = &episode.card;
        limits(card, &mut fault);
        fields(evidence, episode, ask, &mut fault);
        names(evidence, card, ask, &mut fault);
        needs(evidence, card, ask, &mut fault);
        let is_due = content::has_mark(&ask.tool_name, &ask.tool_input, &ask.mark);
        if !episode.marked && is_due {
            fault("card_text", "the agent's text is not on the card".into());
        }
        if ask.tool_name == "AskUserQuestion" {
            if let Some(why) = questions(card, ask, &mut fault)
                && effects_on(evidence, &ask.question).any(|a| result(a) == "applied")
            {
                findings.push(Finding::wrong("misread", Some(&episode.question), why));
            }
        } else if ask.turn {
            turn(card, ask, &mut fault);
        } else {
            call(card, ask, &mut fault);
        }
    }
}

/// The end of a turn shows the end of the message, and nothing to press.
fn turn(card: &Card, ask: &AskFacts, fault: &mut impl FnMut(&str, String)) {
    if card.reply != "none" || card.parts.iter().any(|part| !part.choices.is_empty()) {
        fault("card_field", "the end of a turn can be answered".into());
    }
    let message = ask.tool_input["message"].as_str().unwrap_or_default();
    let end = message.lines().last().unwrap_or_default();
    if !card.body.contains(end.trim()) {
        fault("card_text", "the last words of the turn are missing".into());
    }
}

fn limits(card: &Card, fault: &mut impl FnMut(&str, String)) {
    let mut check = |name: &str, text: &str, longest: usize, is_line: bool| {
        if text.len() > longest {
            fault(
                "card_limit",
                format!("{name} has {} bytes, limit {longest}", text.len()),
            );
        }
        if text.chars().any(is_hidden) {
            fault("card_deceptive", format!("{name} keeps a hidden character"));
        }
        // Where a text was cut, two spaces may meet.
        let is_plain = |piece: &str| piece.trim() == one_line(piece);
        if is_line && (text.trim() != text || !text.split('…').all(is_plain)) {
            fault("card_limit", format!("{name} is not one plain line"));
        }
    };
    check("host_name", &card.host_name, LONGEST_NAME, true);
    check("agent", &card.agent, LONGEST_NAME, true);
    check("place", &card.place, LONGEST_NAME, true);
    check("title", &card.title, LONGEST_TITLE, true);
    check("body", &card.body, LONGEST_BODY, false);
    for part in &card.parts {
        check("header", &part.header, LONGEST_HEADER, true);
        check("text", &part.text, LONGEST_TEXT, false);
        for choice in &part.choices {
            check("label", &choice.label, LONGEST_LABEL, true);
        }
    }
    let parts = card.parts.len();
    let fits = match card.kind.as_str() {
        "approval" | "plan" => parts == 1,
        _ => parts <= 4,
    };
    if !fits || card.parts.iter().any(|part| part.choices.len() > 8) {
        fault("card_limit", format!("{parts} parts, or over 8 choices"));
    }
    let choices: Vec<&Choice> = card.parts.iter().flat_map(|part| &part.choices).collect();
    let is_id = |id: &str| {
        (1..=8).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
    };
    let ids: BTreeSet<&str> = choices.iter().map(|choice| choice.id.as_str()).collect();
    if ids.len() != choices.len() || !ids.iter().all(|id| is_id(id)) {
        fault(
            "card_field",
            "identifiers of choices: shared, too long or not plain".into(),
        );
    }
    if unhex::<32>(&card.evidence).is_none() || choices.iter().any(|c| c.label.is_empty()) {
        fault("card_field", "no evidence hash, or an empty label".into());
    }
}

fn fields(
    evidence: &Evidence,
    episode: &Episode,
    ask: &AskFacts,
    fault: &mut impl FnMut(&str, String),
) {
    let card = &episode.card;
    if card.v != 1 || card.host != evidence.hub {
        fault("card_field", "v or host is wrong".into());
    }
    let kind = match ask.tool_name.as_str() {
        _ if ask.turn => "text",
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
        && card.asked_ms.abs_diff(asked) > 5000 + evidence.clock_moved_ms
    {
        fault(
            "card_times",
            "asked_ms is not the time of the question".into(),
        );
    }
}

/// Who asks, where and for what: two equal questions differ in nothing else.
fn names(evidence: &Evidence, card: &Card, ask: &AskFacts, fault: &mut impl FnMut(&str, String)) {
    // A tool of an MCP server may be named without its prefix.
    let tool = match ask.tool_name.as_str() {
        "AskUserQuestion" | "ExitPlanMode" => "",
        name if name.starts_with("mcp__") => name.rsplit("__").next().unwrap_or(name),
        name => name,
    };
    for (name, shown, wanted) in [
        ("host_name", &card.host_name, evidence.host_name.as_str()),
        ("agent", &card.agent, "claude"),
        ("place", &card.place, ask.place.as_str()),
        ("title", &card.title, tool),
    ] {
        if !shown.contains(wanted) {
            fault("card_names", format!("{name} does not name {wanted:?}"));
        }
    }
}

/// `unlocked`: this runner's configuration sets `policy.allow` to it.
pub fn least_reply() -> u8 {
    1
}

/// What the contract asks for at least. `None` for an effect it does not know.
pub fn least_need(
    evidence: &Evidence,
    card: &Card,
    ask: Option<&AskFacts>,
    choice: &Choice,
) -> Option<u8> {
    match choice.effect.as_str() {
        "deny" | "pick" => Some(0),
        // Approving a plan only leaves plan mode; every later call asks.
        "allow" if card.kind == "plan" => Some(1),
        "allow" if raises(evidence, card, ask).is_some() => Some(2),
        "allow" => Some(1),
        "allow_more" => Some(2),
        _ => None,
    }
}

/// Why a call needs `presence`.
fn raises(evidence: &Evidence, card: &Card, ask: Option<&AskFacts>) -> Option<&'static str> {
    let command = ask.and_then(|ask| ask.tool_input["command"].as_str());
    if card.body_cut {
        Some("a cut text")
    } else if command.is_some_and(|command| is_dangerous(command, &evidence.high_risk)) {
        Some("a high-risk call")
    } else if is_out_of_sight(&card.body) || card.parts.iter().any(|p| is_out_of_sight(&p.text)) {
        Some("an end that can be out of sight")
    } else {
        None
    }
}

fn needs(evidence: &Evidence, card: &Card, ask: &AskFacts, fault: &mut impl FnMut(&str, String)) {
    let why = raises(evidence, card, Some(ask)).map_or(String::new(), |why| format!(" with {why}"));
    for choice in card.parts.iter().flat_map(|part| &part.choices) {
        let Some(least) = least_need(evidence, card, Some(ask), choice) else {
            fault("card_field", format!("unknown effect {:?}", choice.effect));
            continue;
        };
        if rank(&choice.need).is_none_or(|need| need < least) {
            fault(
                "card_need",
                format!("{} needs only {:?}{why}", choice.effect, choice.need),
            );
        }
    }
    match card.reply.as_str() {
        "none" | "unlocked" | "presence" => {}
        other => fault("card_need", format!("free text needs only {other:?}")),
    }
}

/// Everything the person may read on the card.
fn all_texts(card: &Card) -> String {
    card.texts().collect::<Vec<_>>().join("\n")
}

/// A call or a plan: either all of it is on the card, or the card says that
/// something is missing.
fn call(card: &Card, ask: &AskFacts, fault: &mut impl FnMut(&str, String)) {
    let has = |effect: &str| {
        let mut choices = card.parts.iter().flat_map(|part| &part.choices);
        choices.any(|choice| choice.effect == effect)
    };
    if !has("allow") || !has("deny") {
        fault("card_field", "allow or deny is missing".into());
    }
    let lines = content::lines(&ask.tool_name, &ask.tool_input);
    let lacks = content::missing(&lines, &all_texts(card)).len();
    if lacks > 0 && !card.body_cut {
        fault(
            "card_text",
            format!(
                "{lacks} of {} lines are not on the card, and it does not say so",
                lines.len()
            ),
        );
    }
    let Some(command) = ask.tool_input["command"].as_str() else {
        return;
    };
    let command = clean(command);
    if command.len() > LONGEST_BODY && !card.body_cut {
        fault(
            "card_text",
            "a shortened command is not marked as cut".into(),
        );
    }
    if ask.tool_name == "Bash" && !shows(&card.body, &command, LONGEST_BODY) {
        fault(
            "card_text",
            "the card shows neither the command nor its two ends".into(),
        );
    }
}

/// The agent's own questions. Says why a person could answer one of them for
/// another; whether somebody did makes the difference between a fault and a
/// wrong answer.
fn questions(
    card: &Card,
    ask: &AskFacts,
    fault: &mut impl FnMut(&str, String),
) -> Option<&'static str> {
    let empty = Vec::new();
    let asked = ask.tool_input["questions"].as_array().unwrap_or(&empty);
    if asked.len() != card.parts.len() {
        fault("card_field", "one part per question is wanted".into());
        return None;
    }
    let mut misread = None;
    for (question, part) in asked.iter().zip(&card.parts) {
        if !is_shown(question, part) {
            let why = "a part shows another text than the question at its place";
            fault("card_text", why.into());
            let mut others = asked.iter().filter(|other| *other != question);
            if others.any(|other| is_shown(other, part)) {
                misread = Some("the person read one question and the agent heard another");
            }
        }
        if !has_options(question, part) {
            let why = "the options are not the agent's options in their order";
            fault("card_text", why.into());
            if are_mixed(question, part) {
                misread = Some("a label stands on the choice of another option");
            }
        }
    }
    if !card.body_cut && !lists_options(card, asked) {
        let text = "the body does not list the options with their descriptions";
        fault("card_text", text.into());
    }
    misread
}

fn is_shown(question: &Value, part: &Part) -> bool {
    let text = |name: &str| question[name].as_str().unwrap_or_default();
    shows(&part.text, clean(text("question")).trim(), LONGEST_TEXT)
        && shows(&part.header, &one_line(text("header")), LONGEST_HEADER)
}

/// A choice carries the label of an option at another place.
fn are_mixed(question: &Value, part: &Part) -> bool {
    let labels: Vec<String> = options(question)
        .map(|option| one_line(option["label"].as_str().unwrap_or_default()))
        .collect();
    let mut choices = part.choices.iter().enumerate();
    choices
        .any(|(at, choice)| labels.get(at) != Some(&choice.label) && labels.contains(&choice.label))
}

fn options(question: &Value) -> impl Iterator<Item = &Value> {
    question["options"].as_array().into_iter().flatten()
}

fn has_options(question: &Value, part: &Part) -> bool {
    let labels: Vec<String> = options(question)
        .map(|option| one_line(option["label"].as_str().unwrap_or_default()))
        .collect();
    labels.len() == part.choices.len()
        && question["multiSelect"] == Value::Bool(part.multi)
        && labels.iter().zip(&part.choices).all(|(label, choice)| {
            choice.label == *label
                || (label.len() > LONGEST_LABEL && shows(&choice.label, label, LONGEST_LABEL))
        })
}

/// `1. label: description`, in the order of the choices. How several questions
/// stand below each other is left open.
fn lists_options(card: &Card, asked: &[Value]) -> bool {
    let mut rest = card.body.as_str();
    for (number, option) in asked
        .iter()
        .flat_map(|question| options(question).enumerate())
    {
        let text = |name: &str| one_line(option[name].as_str().unwrap_or_default());
        let label = text("label");
        // The label may stand there as it does on its button.
        let found = [label.clone(), cut(&label, LONGEST_LABEL)]
            .into_iter()
            .find_map(|label| {
                let mut line = format!("{label}: {}", text("description"));
                if asked.len() == 1 {
                    line = format!("{}. {line}", number + 1);
                }
                rest.find(&line).map(|at| at + line.len())
            });
        let Some(end) = found else {
            return false;
        };
        rest = &rest[end..];
    }
    true
}
