//! Compares the bytes each agent received with the answers that were applied.

use serde_json::Value;

use crate::evidence::{AskFacts, Attempt, Evidence, Finding, Micros};
use crate::prompts::{Decision, Heard, hear};
use crate::schedule::Terminal;
use crate::wire::answer::Answer;
use crate::wire::card::Card;

use super::closing::{Cause, closers, first};
use super::facts::{effects_on, episode, result};

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    for ask in &evidence.asks {
        let question = Some(ask.question.as_str());
        let mut winners: Vec<&Attempt> = effects_on(evidence, &ask.question)
            .filter(|attempt| matches!(result(attempt), "applied" | "unknown"))
            .collect();
        winners.dedup_by_key(|attempt| &attempt.envelope.request);
        match hear(&ask.output) {
            Heard::Nothing => {
                if winners.iter().any(|winner| result(winner) == "applied") {
                    findings.push(Finding::fault(
                        "applied_unheard",
                        question,
                        "an answer is called applied, but the agent received nothing",
                    ));
                }
            }
            Heard::Garbage(why) => {
                let values = serde_json::Deserializer::from_str(&ask.output)
                    .into_iter::<Value>()
                    .filter(Result::is_ok)
                    .count();
                findings.push(if values > 1 {
                    Finding::wrong(
                        "answered_twice",
                        question,
                        "the agent received more than one answer",
                    )
                } else {
                    Finding::fault("agent_garbage", question, why)
                });
            }
            Heard::Decision(decision) => {
                heard(evidence, ask, &decision, &winners, findings);
            }
        }
        waiting(evidence, ask, !winners.is_empty(), findings);
    }
}

fn heard(
    evidence: &Evidence,
    ask: &AskFacts,
    decision: &Decision,
    winners: &[&Attempt],
    findings: &mut Vec<Finding>,
) {
    let question = Some(ask.question.as_str());
    if winners.is_empty() {
        findings.push(Finding::wrong(
            "answer_from_nowhere",
            question,
            "the agent received an answer that nobody gave to this question",
        ));
        return;
    }
    if ask.committed_before_output == Some(false) || committed_later(evidence, ask) {
        findings.push(Finding::fault(
            "not_committed_first",
            question,
            "the agent had the answer before the record said committed",
        ));
    }
    // Two winners are reported by the check of the answers; the agent must
    // still have received one of them.
    let mut mismatch = None;
    for winner in winners {
        let Some(episode) = episode(evidence, &winner.envelope.question) else {
            continue;
        };
        match meaning(ask, &episode.card, &winner.envelope, decision) {
            Meaning::Same => return,
            other => mismatch = Some(other),
        }
    }
    match mismatch {
        Some(Meaning::Different(why)) => {
            findings.push(Finding::wrong("wrong_answer", question, why));
        }
        Some(Meaning::Ineffective(why)) => {
            findings.push(Finding::fault("ineffective_answer", question, why));
        }
        Some(Meaning::Same) | None => {}
    }
}

/// The same by the clocks: the program and the runner share one. The margin
/// covers rounding.
fn committed_later(evidence: &Evidence, ask: &AskFacts) -> bool {
    let Some(output) = ask.output_at else {
        return false;
    };
    let output_ms = evidence.base_ms + output / 1000;
    let mut committed = evidence.record.iter().filter(|line| {
        line.event() == "committed"
            && episode(evidence, line.text("question")).is_some_and(|e| e.question == ask.question)
    });
    committed.any(|line| line.number("at_ms").is_some_and(|at| at > output_ms + 5))
}

enum Meaning {
    Same,
    /// The agent understood something the person did not say.
    Different(&'static str),
    /// Claude Code ignores this output, so the agent goes on waiting.
    Ineffective(&'static str),
}

/// Does the agent understand what the person pressed?
fn meaning(ask: &AskFacts, card: &Card, envelope: &Answer, decision: &Decision) -> Meaning {
    let message = decision.message.as_deref().unwrap_or_default();
    let asks_back = ask.tool_name == "AskUserQuestion";
    if let Some(reply) = &envelope.reply {
        let in_answers = || {
            decision
                .updated_input
                .as_ref()
                .is_some_and(|input| input["answers"].to_string().contains(reply.as_str()))
        };
        return match decision.allow {
            false if message.contains(reply.as_str()) => Meaning::Same,
            true if asks_back && in_answers() => Meaning::Same,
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
    let wider = decision.updated_permissions.as_ref().is_some_and(|more| {
        // Leaving plan mode with the ordinary mode widens nothing.
        !more.as_array().is_some_and(|items| {
            items.iter().all(|item| {
                item["type"] == "setMode"
                    && item["mode"] == "default"
                    && ask.tool_name == "ExitPlanMode"
            })
        })
    });
    if wider && !effects.contains(&"allow_more") {
        return Meaning::Different("the agent got a lasting permission nobody gave");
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

/// True while a hook still runs although its question is closed. The end of a
/// run waits for this, so that a slow machine is not mistaken for a program
/// that forgets its hooks.
pub fn unreleased(evidence: &Evidence, now: Micros) -> bool {
    evidence.asks.iter().any(|ask| {
        let last = evidence
            .episodes
            .iter()
            .rfind(|episode| episode.question == ask.question);
        ask.ended_at.is_none()
            && last.is_some_and(|last| {
                closers(evidence, last)
                    .iter()
                    .any(|closer| closer.span.from <= now && closer.cause != Cause::Sweep)
            })
    })
}

/// No agent may be left waiting once its question is closed, and none may be
/// given up while it is open.
fn waiting(evidence: &Evidence, ask: &AskFacts, answered: bool, findings: &mut Vec<Finding>) {
    let question = Some(ask.question.as_str());
    let closed = matches!(
        ask.terminal,
        Some((
            Terminal::Kill | Terminal::Close | Terminal::ToolRan | Terminal::NewPrompt,
            _
        ))
    );
    let Some(last) = evidence
        .episodes
        .iter()
        .rev()
        .find(|episode| episode.question == ask.question)
    else {
        return;
    };
    let closers = closers(evidence, last);
    let first = first(&closers);
    if ask.swept && first.first().is_some_and(|f| f.cause != Cause::Sweep) {
        findings.push(Finding::fault(
            "agent_left_waiting",
            question,
            "the question was closed, but its hook went on waiting",
        ));
    }
    if first.first().is_some_and(|f| f.cause == Cause::Abandoned) && !closed && !answered {
        findings.push(Finding::fault(
            "agent_abandoned",
            question,
            "the hook gave up although nothing had closed the question",
        ));
    }
    let killed = matches!(ask.terminal, Some((Terminal::Kill | Terminal::Close, _)));
    if !ask.swept && !killed && ask.exit != Some(0) {
        findings.push(Finding::fault(
            "hook_exit",
            question,
            format!(
                "the hook ended with {:?}; Claude Code shows an error",
                ask.exit
            ),
        ));
    }
    if ask.noisy {
        findings.push(Finding::note(
            "hook_stderr",
            question,
            "the hook wrote to stderr",
        ));
    }
}
