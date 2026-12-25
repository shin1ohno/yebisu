//! What a decided answer means for the waiting hook, and the checks of an
//! envelope before any question is looked at.

use serde_json::{Value, json};
use yebisu_bell_trial::wire::answer::{Answer, PartAnswer};
use yebisu_bell_trial::wire::card::{Card, rank};
use yebisu_bell_trial::wire::frame::{unb64, unhex};
use yebisu_bell_trial::wire::keys::verify;

use crate::cards::is_plain;
use crate::devices::Device;
use crate::mutant::Mutant;

/// Step 1.
pub fn is_well_formed(answer: &Answer) -> bool {
    let texts = answer
        .answers
        .iter()
        .filter_map(|part| part.text.as_ref())
        .chain(answer.reply.as_ref());
    let is_part = |part: &PartAnswer| {
        let mut choices = part.choices.clone();
        choices.sort_unstable();
        choices.dedup();
        choices.len() == part.choices.len() && (!choices.is_empty() || part.text.is_some())
    };
    answer.v == 1
        && unhex::<16>(&answer.device).is_some()
        && unhex::<16>(&answer.question).is_some()
        && unhex::<16>(&answer.request).is_some()
        && unhex::<32>(&answer.host).is_some()
        && unhex::<32>(&answer.digest).is_some()
        && unb64(&answer.signature).is_some_and(|bytes| bytes.len() == 64)
        && rank(&answer.level).is_some()
        && answer.reply.is_some() == answer.answers.is_empty()
        && answer.answers.iter().all(is_part)
        && texts
            .into_iter()
            .all(|text| text.len() <= 2000 && is_plain(text))
}

/// Step 2.
pub fn is_authorised(answer: &Answer, device: Option<&Device>, mutant: Mutant) -> bool {
    if mutant.is("ignores-signature") {
        return true;
    }
    let Some(device) = device else {
        return false;
    };
    let genuine = |key: &str| {
        answer.signed_bytes().is_some_and(|bytes| {
            unb64(key)
                .zip(unb64(&answer.signature))
                .is_some_and(|(key, signature)| verify(&key, &bytes, &signature))
        })
    };
    match answer.level.as_str() {
        "presence" => {
            device.presence.as_deref().is_some_and(genuine)
                || (mutant.is("everyday-as-presence") && genuine(&device.everyday))
        }
        _ => genuine(&device.everyday),
    }
}

/// Step 6: `None` when the answer fits.
pub fn misfit(card: &Card, answer: &Answer, mutant: Mutant) -> Option<&'static str> {
    let level = rank(&answer.level).unwrap_or_default();
    let mut need = 0;
    if answer.reply.is_some() {
        let Some(least) = rank(&card.reply) else {
            return Some("not_offered");
        };
        need = least;
    } else {
        if answer.answers.len() != card.parts.len() {
            return Some("not_offered");
        }
        for (part, given) in card.parts.iter().zip(&answer.answers) {
            let words = usize::from(given.text.is_some());
            let count = given.choices.len() + words;
            if count == 0 || (count > 1 && !part.multi && !mutant.is("ignores-single-choice")) {
                return Some("not_offered");
            }
            if words == 1 {
                if !part.custom {
                    return Some("not_offered");
                }
                need = need.max(1);
            }
            for id in &given.choices {
                let Some(choice) = part.choices.iter().find(|choice| choice.id == *id) else {
                    return Some("not_offered");
                };
                need = need.max(rank(&choice.need).unwrap_or(2));
            }
        }
    }
    (level < need && !mutant.is("ignores-need")).then_some("needs_more_trust")
}

/// What the agent asked, as it asked it.
pub struct Call<'a> {
    pub tool: &'a str,
    pub input: &'a Value,
    pub suggestions: &'a Value,
}

/// The one JSON object for the hook's standard output.
pub fn output(call: &Call<'_>, card: &Card, answer: &Answer, mutant: Mutant) -> String {
    let decision = decide(call, card, answer, mutant);
    json!({ "hookSpecificOutput": {
        "hookEventName": "PermissionRequest", "decision": decision
    } })
    .to_string()
}

fn decide(call: &Call<'_>, card: &Card, answer: &Answer, mutant: Mutant) -> Value {
    let Call { tool, input, .. } = *call;
    if let Some(reply) = &answer.reply {
        if tool == "AskUserQuestion" {
            let question = input["questions"][0]["question"].as_str();
            let mut updated = input.clone();
            updated["answers"] = json!({ question.unwrap_or_default(): reply });
            return json!({ "behavior": "allow", "updatedInput": updated });
        }
        return if mutant.is("reply-as-allow") {
            json!({ "behavior": "allow" })
        } else {
            json!({ "behavior": "deny", "message": reply })
        };
    }
    let effects: Vec<&str> = answer
        .answers
        .iter()
        .zip(&card.parts)
        .flat_map(|(given, part)| {
            part.choices
                .iter()
                .filter(|c| given.choices.contains(&c.id))
        })
        .map(|choice| choice.effect.as_str())
        .collect();
    if effects.contains(&"deny") {
        let mut decision = json!({ "behavior": "deny", "message": "Denied from a device." });
        if mutant.is("stops-the-agent") {
            decision["interrupt"] = json!(true);
        }
        return decision;
    }
    let mut decision = json!({ "behavior": "allow" });
    if mutant.is("bare-allow") {
        return decision;
    }
    if mutant.is("widens-permission") {
        decision["updatedPermissions"] = rule(json!({ "toolName": tool }));
    }
    if effects.contains(&"allow_more") && !mutant.is("forgets-the-permission") {
        decision["updatedPermissions"] = if mutant.is("widens-the-proposal") {
            rule(json!({ "toolName": tool }))
        } else {
            // No longer than this session, wherever the agent would keep it.
            let mut rules = call.suggestions.clone();
            for rule in rules.as_array_mut().into_iter().flatten() {
                rule["destination"] = json!("session");
            }
            rules
        };
    }
    match tool {
        "ExitPlanMode" => {
            decision["updatedInput"] = input.clone();
            decision["updatedPermissions"] =
                json!([{ "type": "setMode", "mode": "default", "destination": "session" }]);
        }
        "AskUserQuestion" => {
            let mut updated = input.clone();
            updated["answers"] = answers(input, card, answer, mutant);
            decision["updatedInput"] = updated;
        }
        _ => {}
    }
    decision
}

fn rule(rule: Value) -> Value {
    json!([{
        "type": "addRules", "behavior": "allow", "destination": "session", "rules": [rule],
    }])
}

fn answers(input: &Value, card: &Card, answer: &Answer, mutant: Mutant) -> Value {
    let questions = input["questions"].as_array().cloned().unwrap_or_default();
    let mut answers = serde_json::Map::new();
    for ((question, part), given) in questions.iter().zip(&card.parts).zip(&answer.answers) {
        let mut chosen: Vec<String> = given
            .choices
            .iter()
            .filter_map(|id| {
                let at = part.choices.iter().position(|choice| choice.id == *id)?;
                let at = if mutant.is("picks-the-next") {
                    (at + 1) % part.choices.len()
                } else {
                    at
                };
                Some(question["options"][at]["label"].as_str()?.to_owned())
            })
            .collect();
        chosen.extend(given.text.clone());
        let text = question["question"].as_str().unwrap_or_default().to_owned();
        answers.insert(text, Value::String(chosen.join(", ")));
    }
    Value::Object(answers)
}
