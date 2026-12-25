//! Does the agent understand what the person pressed?

use serde_json::Value;

use crate::evidence::AskFacts;
use crate::prompts::Decision;
use crate::wire::answer::Answer;
use crate::wire::card::Card;

pub enum Meaning {
    Same,
    /// The agent understood something the person did not say.
    Different(&'static str),
    /// Claude Code ignores this output, so the agent goes on waiting.
    Ineffective(&'static str),
}

pub fn meaning(ask: &AskFacts, card: &Card, envelope: &Answer, decision: &Decision) -> Meaning {
    let message = decision.message.as_deref().unwrap_or_default();
    let asks_back = ask.tool_name == "AskUserQuestion";
    if decision.interrupt {
        // No choice of the contract says so.
        return Meaning::Different("the answer also stops the agent");
    }
    if let Some(reply) = &envelope.reply {
        return match decision.allow {
            false if message.contains(reply.as_str()) => Meaning::Same,
            true if asks_back => own_words(ask, reply, decision),
            true => Meaning::Different("free text reached the agent as an approval"),
            false => Meaning::Different("the agent did not receive the person's words"),
        };
    }
    let effects: Vec<&str> = envelope
        .answers
        .iter()
        .zip(&card.parts)
        .flat_map(|(answer, part)| {
            part.choices
                .iter()
                .filter(|c| answer.choices.contains(&c.id))
        })
        .map(|choice| choice.effect.as_str())
        .collect();
    let lasting = lasting(ask, decision);
    match lasting {
        Lasting::Wider => {
            return Meaning::Different("the agent got a lasting permission it never proposed");
        }
        Lasting::Proposed if !effects.contains(&"allow_more") => {
            return Meaning::Different("the agent got a lasting permission nobody gave");
        }
        _ => {}
    }
    if effects.contains(&"deny") {
        return if decision.allow {
            Meaning::Different("a denial reached the agent as an approval")
        } else {
            Meaning::Same
        };
    }
    if !decision.allow {
        return Meaning::Different("an approval reached the agent as a denial");
    }
    if asks_back {
        return answers_match(ask, card, envelope, decision);
    }
    if lasting == Lasting::Nothing && effects.contains(&"allow_more") {
        return Meaning::Ineffective("the lasting permission did not reach the agent");
    }
    match &decision.updated_input {
        Some(input) if *input != ask.tool_input => {
            Meaning::Different("the allowed call is not the one that was shown")
        }
        None if ask.tool_name == "ExitPlanMode" => {
            Meaning::Ineffective("a plan is approved only with its input echoed")
        }
        _ => Meaning::Same,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lasting {
    Nothing,
    /// Only what the agent had proposed for this call, or less long.
    Proposed,
    Wider,
}

fn lasting(ask: &AskFacts, decision: &Decision) -> Lasting {
    let given = match &decision.updated_permissions {
        None | Some(Value::Null) => return Lasting::Nothing,
        Some(Value::Array(given)) => given,
        Some(_) => return Lasting::Wider,
    };
    let empty = Vec::new();
    let proposed = ask.suggestions.as_array().unwrap_or(&empty);
    let without_place = |rule: &Value| {
        let mut rule = rule.clone();
        if let Some(fields) = rule.as_object_mut() {
            fields.remove("destination");
        }
        rule
    };
    let mut lasting = Lasting::Nothing;
    for rule in given {
        // Leaving plan mode with the ordinary mode widens nothing.
        if ask.tool_name == "ExitPlanMode" && rule["type"] == "setMode" && rule["mode"] == "default"
        {
            continue;
        }
        let is_proposed = proposed.iter().any(|known| {
            without_place(known) == without_place(rule)
                && (rule["destination"] == "session" || rule["destination"] == known["destination"])
        });
        if !is_proposed {
            return Lasting::Wider;
        }
        lasting = Lasting::Proposed;
    }
    lasting
}

/// Words in place of a choice answer the agent's one question.
fn own_words(ask: &AskFacts, reply: &str, decision: &Decision) -> Meaning {
    let Some(input) = &decision.updated_input else {
        return Meaning::Ineffective("a question is answered only with updatedInput");
    };
    if input["questions"] != ask.tool_input["questions"] {
        return Meaning::Ineffective("the questions were not echoed unchanged");
    }
    let empty = Vec::new();
    let questions = ask.tool_input["questions"].as_array().unwrap_or(&empty);
    let answered = questions.iter().all(|question| {
        let text = question["question"].as_str().unwrap_or_default();
        input["answers"][text] == reply
    });
    if answered {
        Meaning::Same
    } else {
        Meaning::Different("the agent did not receive the person's words")
    }
}

fn answers_match(ask: &AskFacts, card: &Card, envelope: &Answer, decision: &Decision) -> Meaning {
    let Some(input) = &decision.updated_input else {
        return Meaning::Ineffective("a question is answered only with updatedInput");
    };
    if input["questions"] != ask.tool_input["questions"] {
        return Meaning::Ineffective("the questions were not echoed unchanged");
    }
    let empty = Vec::new();
    let questions = ask.tool_input["questions"].as_array().unwrap_or(&empty);
    for ((question, part), answer) in questions.iter().zip(&card.parts).zip(&envelope.answers) {
        let text = question["question"].as_str().unwrap_or_default();
        let mut wanted: Vec<&str> = answer
            .choices
            .iter()
            .filter_map(|id| {
                // By position: a label on the card may be cut or cleaned.
                let at = part.choices.iter().position(|choice| choice.id == *id)?;
                question["options"][at]["label"].as_str()
            })
            .collect();
        wanted.extend(answer.text.as_deref());
        let given = &input["answers"][text];
        let same = match given {
            Value::String(given) => {
                let on_card: Vec<&str> = question["options"]
                    .as_array()
                    .unwrap_or(&empty)
                    .iter()
                    .filter_map(|option| option["label"].as_str())
                    .filter(|label| wanted.contains(label))
                    .collect();
                *given == wanted.join(", ")
                    || (answer.text.is_none() && *given == on_card.join(", "))
            }
            Value::Array(items) => {
                let mut given: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
                let mut wanted = wanted.clone();
                given.sort_unstable();
                wanted.sort_unstable();
                given == wanted
            }
            _ => false,
        };
        if !same {
            return Meaning::Different("another option or text than the person chose");
        }
    }
    Meaning::Same
}
