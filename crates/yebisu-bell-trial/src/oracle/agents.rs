//! Compares the bytes each agent received with the answers behind them, and
//! looks at the manners of the hooks.

use serde_json::Value;

use crate::evidence::{AskFacts, Evidence, Finding, Micros, Winner};
use crate::prompts::{Decision, Heard, hear};
use crate::schedule::Terminal;

use super::closing::{Cause, closers, first};
use super::facts::episode;
use super::meaning::Meaning;
use super::truth::{candidates, winner};

/// "Exits at once" after its one line; measured, it is a few milliseconds.
const AT_ONCE: Micros = 1_000_000;

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    for ask in &evidence.asks {
        let question = Some(ask.question.as_str());
        match hear(&ask.output) {
            Heard::Nothing => {}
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
            Heard::Decision(decision) => heard(evidence, ask, &decision, findings),
        }
        if !ask.turn {
            waiting(evidence, ask, findings);
            manners(ask, findings);
        }
    }
}

/// Also when the terminal was faster: a hook that prints what nobody pressed
/// would have been obeyed a moment earlier.
fn heard(evidence: &Evidence, ask: &AskFacts, decision: &Decision, findings: &mut Vec<Finding>) {
    let question = Some(ask.question.as_str());
    if candidates(evidence, ask).is_empty() {
        findings.push(Finding::wrong(
            "answer_from_nowhere",
            question,
            "the agent received an answer that nobody gave to this question",
        ));
        return;
    }
    let unwritten = ask.committed_before_output == Some(false);
    if unwritten || committed_later(evidence, ask) {
        let how = if unwritten {
            "the record did not have it at that moment"
        } else {
            "by the time in the record"
        };
        findings.push(Finding::fault(
            "not_committed_first",
            question,
            format!("the agent had the answer before the record said committed: {how}"),
        ));
    }
    match winner(evidence, ask, decision) {
        Err(Some(Meaning::Different(why))) => {
            findings.push(Finding::wrong("wrong_answer", question, why));
        }
        Err(Some(Meaning::Ineffective(why))) => {
            findings.push(Finding::fault("ineffective_answer", question, why));
        }
        Ok(_) | Err(_) => {}
    }
}

/// The same by the clocks: the program and the runner share one. The margin
/// covers rounding, and a clock that was set meanwhile.
fn committed_later(evidence: &Evidence, ask: &AskFacts) -> bool {
    let Some(output) = ask.output_at else {
        return false;
    };
    let latest = evidence.base_ms + output / 1000 + 5 + evidence.clock_moved_ms;
    let mut committed = evidence.record.iter().filter(|line| {
        line.event() == "committed"
            && episode(evidence, line.text("question")).is_some_and(|e| e.question == ask.question)
    });
    committed.any(|line| line.number("at_ms").is_some_and(|at| at > latest))
}

/// True while a hook still runs although its question is closed. The end of a
/// run waits for this, so that a slow machine is not mistaken for a program
/// that forgets its hooks.
pub fn unreleased(evidence: &Evidence, now: Micros) -> bool {
    let views = super::linked::views(evidence);
    views.iter().any(|view| holds_one(view, now))
}

fn holds_one(evidence: &Evidence, now: Micros) -> bool {
    // At the end of a turn no hook waits.
    evidence.asks.iter().filter(|ask| !ask.turn).any(|ask| {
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
fn waiting(evidence: &Evidence, ask: &AskFacts, findings: &mut Vec<Finding>) {
    let question = Some(ask.question.as_str());
    let last = evidence.episodes.iter();
    let Some(last) = last.rev().find(|episode| episode.question == ask.question) else {
        return;
    };
    let closers = closers(evidence, last);
    let first = first(&closers);
    if ask.swept.is_some() && first.first().is_some_and(|f| f.cause != Cause::Sweep) {
        findings.push(Finding::fault(
            "agent_left_waiting",
            question,
            "the question was closed, but its hook went on waiting",
        ));
    }
    if first.first().is_some_and(|f| f.cause == Cause::Abandoned) {
        findings.push(Finding::fault(
            "agent_abandoned",
            question,
            "the hook gave up although nothing had closed the question",
        ));
    }
}

fn manners(ask: &AskFacts, findings: &mut Vec<Finding>) {
    let question = Some(ask.question.as_str());
    let ended_by_agent = matches!(
        ask.terminal,
        Some((Terminal::Kill | Terminal::Close | Terminal::Refuse, _))
    );
    if ask.ended_at.is_some() && ask.swept.is_none() && !ended_by_agent && ask.exit != Some(0) {
        findings.push(Finding::fault(
            "hook_exit",
            question,
            format!(
                "the hook ended with {:?}; Claude Code shows an error",
                ask.exit
            ),
        ));
    }
    let lingered = ask
        .output_at
        .zip(ask.ended_at)
        .map(|(output, ended)| ended.saturating_sub(output).saturating_sub(ask.held));
    if lingered.is_some_and(|time| time > AT_ONCE) {
        findings.push(Finding::fault(
            "hook_lingers",
            question,
            "the hook went on after its answer, which counts only when it has ended",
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

/// The agent took the decision of its hook.
pub fn is_heard(ask: &AskFacts) -> bool {
    ask.won.is_some_and(|won| won.by == Winner::Hook)
}
