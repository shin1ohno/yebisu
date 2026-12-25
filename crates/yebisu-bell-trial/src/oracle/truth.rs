//! Whose decision did the agent take? Only the pretended agent knows, and it
//! wrote it down. What the program says about an answer is compared with that.

use crate::evidence::{AskFacts, Attempt, Evidence, Finding, Micros, Winner};
use crate::prompts::Decision;
use crate::schedule::Terminal;

use super::answers::is_fitting;
use super::facts::{effects_on, episode, has_twin, is_same_press, picked, result, unanswered_on};
use super::meaning::{Meaning, meaning};

/// The answers that may stand behind what this agent's hook printed: those the
/// program says it handed over, and those it had no time to speak about.
pub fn candidates<'a>(evidence: &'a Evidence, ask: &'a AskFacts) -> Vec<&'a Attempt> {
    effects_on(evidence, &ask.question)
        .chain(
            unanswered_on(evidence, &ask.question).filter(|attempt| is_fitting(evidence, attempt)),
        )
        .collect()
}

/// The one among them that the decision speaks of.
pub fn winner<'a>(
    evidence: &'a Evidence,
    ask: &'a AskFacts,
    decision: &Decision,
) -> Result<&'a Attempt, Option<Meaning>> {
    let mut mismatch = None;
    for attempt in candidates(evidence, ask) {
        let Some(episode) = episode(evidence, &attempt.envelope.question) else {
            continue;
        };
        match meaning(ask, &episode.card, &attempt.envelope, decision) {
            Meaning::Same => return Ok(attempt),
            other => mismatch = Some(other),
        }
    }
    Err(mismatch)
}

/// Whether the word about this answer is what the agent did with it. The
/// content is compared elsewhere.
pub fn check(evidence: &Evidence, ask: &AskFacts, attempt: &Attempt, findings: &mut Vec<Finding>) {
    let word = result(attempt);
    let mut fault = |code: &str, text: &str| {
        let text = format!("press {}: {word}, but {text}", attempt.press);
        findings.push(Finding::fault(code, Some(&ask.question), text));
    };
    // Well before the program had to give up looking.
    let in_time = |at: Option<Micros>| {
        at.is_some_and(|at| at < attempt.span.from + evidence.handover_ms * 600)
    };
    let named = ask.won.and_then(|won| won.written);
    match (word, ask.won) {
        ("applied", Some(won)) if won.by == Winner::Hook => {
            if won.written.is_none_or(|at| at > attempt.span.to) {
                fault(
                    "applied_unproven",
                    "the agent had not yet said whose decision it took",
                );
            }
        }
        ("applied", _) => fault("applied_unheard", "the agent did not take it"),
        ("started", _) if !lets_run(evidence, ask, attempt) => {
            fault("started_unseen", "the device had not let the call run");
        }
        ("started", _) if ask.begun.is_none_or(|at| at > attempt.span.to) => {
            fault("started_unseen", "the agent had not begun the call");
        }
        ("started", _) if ask.begun.is_some_and(|at| at < attempt.span.from) => {
            fault("started_unseen", "the call ran before the answer came");
        }
        ("started", _) if named.is_some_and(|at| at + NAMED < attempt.span.to) => {
            fault("proof_ignored", "the agent had said whose decision it took");
        }
        ("started", _) if since(ask).is_some_and(|at| at + SOON < attempt.span.to) => {
            fault("started_late", "the call had been running for seconds");
        }
        ("lost", Some(won)) if won.by == Winner::Terminal => {}
        ("lost", Some(won)) if won.by == Winner::Hook => {
            fault("denied_but_taken", "the agent took it");
        }
        // An agent that was gone by then has certainly not taken it.
        ("lost", Some(won)) if won.by == Winner::Nobody && won.at <= attempt.span.to => {}
        ("lost", _) => fault("lost_unproven", "nobody else had answered"),
        // The contract: a run that finds a commit without a result calls it
        // unknown, whatever the agent has said since.
        ("unknown", _) if after_a_cut(evidence, ask, attempt).is_some() => {}
        ("unknown", Some(won)) if won.by == Winner::Hook && in_time(named) => {
            fault("proof_ignored", "the agent had said that it took it");
        }
        // Only this act leaves a line that names its source.
        ("unknown", Some(_))
            if in_time(named) && matches!(ask.terminal, Some((Terminal::ToolRan, _))) =>
        {
            fault("proof_ignored", "the agent had named the terminal");
        }
        ("unknown", _)
            if in_time(since(ask))
                && lets_run(evidence, ask, attempt)
                && !has_twin(evidence, ask) =>
        {
            fault("start_ignored", "the agent had begun the allowed call");
        }
        _ => {}
    }
}

/// Microseconds after which a name in the transcript must have been noticed.
const NAMED: Micros = 500_000;
/// The device hears "within a second or so" that a long call runs. The rest is
/// for a slow machine.
const SOON: Micros = 3_000_000;
/// A program cannot be sure which call the question is about before the agent
/// had the time to write it down.
const SURE: Micros = 1_000_000;

/// Since when a program can know that the call runs.
fn since(ask: &AskFacts) -> Option<Micros> {
    ask.begun.map(|at| at.max(ask.asked + SURE))
}

/// Whether the answer allows the call as it stands. That a plan or a question
/// goes on does not show with which answer.
fn lets_run(evidence: &Evidence, ask: &AskFacts, attempt: &Attempt) -> bool {
    let has_answer_inside = matches!(ask.tool_name.as_str(), "ExitPlanMode" | "AskUserQuestion");
    !has_answer_inside
        && episode(evidence, &attempt.envelope.question).is_some_and(|episode| {
            let picked = picked(&episode.card, &attempt.envelope);
            !picked.is_empty() && picked.iter().all(|effect| effect.starts_with("allow"))
        })
}

/// The program was killed while it handed over this press, so its result was
/// never told. What may be said about it afterwards: once it was committed, a
/// new start calls it `unknown`, unless the end was written down in time. An
/// answer that never got so far was refused then, or finds a question that
/// nobody knows any more; the record has to say the same.
pub fn after_a_cut(
    evidence: &Evidence,
    ask: &AskFacts,
    attempt: &Attempt,
) -> Option<Vec<&'static str>> {
    let mut earlier = evidence
        .attempts
        .iter()
        .filter(|other| is_same_press(other, attempt) && other.span.before(attempt.span));
    let is_cut = earlier.clone().any(|other| result(other).is_empty());
    let is_told = earlier.any(|other| !result(other).is_empty());
    if !is_cut || is_told {
        return None;
    }
    if !is_committed(evidence, attempt) {
        return Some(vec!["closed", "changed", "not_offered", "needs_more_trust"]);
    }
    Some(match ask.won.map(|won| won.by) {
        Some(Winner::Hook) => vec!["unknown", "started", "applied"],
        Some(Winner::Terminal) => vec!["unknown", "started", "lost"],
        _ => vec!["unknown"],
    })
}

pub fn is_committed(evidence: &Evidence, attempt: &Attempt) -> bool {
    let record = evidence.record_of(&attempt.envelope.host);
    record.iter().any(|line| {
        line.event() == "committed"
            && line.text("request") == attempt.envelope.request
            && line.text("device") == attempt.envelope.device
            && line.text("content") == attempt.content
    })
}
