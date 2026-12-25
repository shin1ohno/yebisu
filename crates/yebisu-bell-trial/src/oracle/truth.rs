//! Whose decision did the agent take? Only the pretended agent knows, and it
//! wrote it down. What the program says about an answer is compared with that.

use crate::evidence::{AskFacts, Attempt, Evidence, Finding, Winner, Won};
use crate::prompts::Decision;
use crate::schedule::Terminal;

use super::answers::is_fitting;
use super::facts::{effects_on, episode, is_same_press, result, unanswered_on};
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
    let in_time = |won: Won| {
        won.written
            .is_some_and(|at| at < attempt.span.from + evidence.handover_ms * 600)
    };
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
        ("lost", Some(won)) if won.by == Winner::Terminal => {}
        ("lost", Some(won)) if won.by == Winner::Hook => {
            fault("denied_but_taken", "the agent took it");
        }
        ("lost", _) => fault("lost_unproven", "nobody else had answered"),
        // The contract: a run that finds a commit without a result calls it
        // unknown, whatever the agent has said since.
        ("unknown", _) if after_a_cut(evidence, ask, attempt).is_some() => {}
        ("unknown", Some(won)) if won.by == Winner::Hook && in_time(won) => {
            fault("proof_ignored", "the agent had said that it took it");
        }
        ("unknown", Some(won)) if in_time(won) => {
            // Only this act leaves a line that names its source.
            if matches!(ask.terminal, Some((Terminal::ToolRan, _))) {
                fault("proof_ignored", "the agent had named the terminal");
            }
        }
        _ => {}
    }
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
        Some(Winner::Hook) => vec!["unknown", "applied"],
        Some(Winner::Terminal) => vec!["unknown", "lost"],
        _ => vec!["unknown"],
    })
}

pub fn is_committed(evidence: &Evidence, attempt: &Attempt) -> bool {
    evidence.record.iter().any(|line| {
        line.event() == "committed"
            && line.text("request") == attempt.envelope.request
            && line.text("device") == attempt.envelope.device
            && line.text("content") == attempt.content
    })
}
