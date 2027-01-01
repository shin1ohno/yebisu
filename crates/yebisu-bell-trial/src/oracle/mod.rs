//! Compares what the agents received, what Apple and the devices saw and what
//! the host record says. It works on the evidence alone and decides for every
//! single answer, again and independently, what had to happen.

use serde::{Deserialize, Serialize};

use crate::evidence::{Evidence, Finding, Severity};

mod agents;
mod answers;
mod cards;
mod closing;
mod facts;
mod latency;
mod linked;
mod meaning;
mod pushes;
mod receipts;
mod record;
mod truth;

pub use agents::unreleased;
pub use closing::EXPIRY_SLACK;
pub use facts::prepare;
pub use latency::{Latency, Times};
pub use pushes::{missing_gone, unpushed};
pub use record::missing_lines;

/// The judgement of one schedule.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Judgement {
    pub schedule: String,
    pub questions: Vec<QuestionVerdict>,
    pub findings: Vec<Finding>,
    pub times: Times,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuestionVerdict {
    pub question: String,
    /// How the question ended, in the words of the contract's `closed`.
    pub ended: String,
    pub answers: usize,
    pub refused: usize,
    /// The agent received something only through an answer to its own question.
    pub right_agent: bool,
    /// It understood what the person pressed.
    pub right_answer: bool,
    pub at_most_once: bool,
    /// Every answer that had to be refused was, for the right reason, and none
    /// else.
    pub refusals_right: bool,
    pub record_complete: bool,
    /// `None`: everything about this question was right.
    pub worst: Option<Severity>,
}

impl Judgement {
    pub fn worst(&self) -> Option<Severity> {
        self.findings
            .iter()
            .map(|finding| finding.severity)
            .max()
            .filter(|severity| *severity > Severity::Note)
    }

    pub fn has(&self, code: &str) -> bool {
        self.findings.iter().any(|finding| finding.code == code)
    }
}

/// Which of the five statements about a question a finding contradicts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Breaks {
    Agent,
    Answer,
    Once,
    Refusals,
    Record,
    /// Something else: cards, pushes, the hook's manners.
    Other,
}

fn breaks(code: &str) -> Breaks {
    match code {
        "answer_from_nowhere" | "question_reused" => Breaks::Agent,
        "wrong_answer" | "misread" | "ineffective_answer" | "applied_unheard" | "agent_garbage" => {
            Breaks::Answer
        }
        "two_applied" | "answered_twice" | "applied_again" | "refused_but_applied" => Breaks::Once,
        "wrong_reason" | "refused_open" | "repeat_differs" | "no_verdict" | "http_status"
        | "echo" | "malformed_accepted" | "applied_unproven" | "denied_but_taken"
        | "lost_unproven" | "proof_ignored" => Breaks::Refusals,
        code if code.ends_with("_applied") => Breaks::Refusals,
        "not_committed_first" => Breaks::Record,
        code if code.starts_with("record_") => Breaks::Record,
        _ => Breaks::Other,
    }
}

pub fn judge(evidence: &Evidence) -> Judgement {
    let mut evidence = evidence.clone();
    prepare(&mut evidence);
    let evidence = &evidence;
    let views = linked::views(evidence);
    let mut findings = evidence.findings.clone();
    for view in &views {
        cards::check(view, &mut findings);
        answers::check(view, &mut findings);
        agents::check(view, &mut findings);
    }
    pushes::check(evidence, &mut findings);
    receipts::check(evidence, &mut findings);
    record::check(evidence, &mut findings);
    if evidence.clock_moved_ms > 0 {
        let text = format!(
            "this machine's wall clock was set by {} ms meanwhile; times are compared with that much more room",
            evidence.clock_moved_ms
        );
        findings.push(Finding::note("clock_was_set", None, text));
    }
    findings.sort_by_key(|finding| std::cmp::Reverse(finding.severity));
    findings.dedup();
    let questions = evidence
        .asks
        .iter()
        .map(|ask| {
            let own: Vec<&Finding> = findings
                .iter()
                .filter(|finding| finding.question.as_ref() == Some(&ask.question))
                .filter(|finding| finding.severity > Severity::Note)
                .collect();
            let keeps = |what| own.iter().all(|finding| breaks(&finding.code) != what);
            let attempts: Vec<_> = facts::attempts_on(evidence, &ask.question).collect();
            let view = views
                .iter()
                .find(|view| facts::ask(view, &ask.question).is_some());
            QuestionVerdict {
                question: ask.question.clone(),
                ended: closing::ended(view.unwrap_or(evidence), ask).to_owned(),
                answers: attempts.len(),
                refused: attempts
                    .iter()
                    .filter(|attempt| !facts::is_taken(facts::result(attempt)))
                    .count(),
                right_agent: keeps(Breaks::Agent),
                right_answer: keeps(Breaks::Answer),
                at_most_once: keeps(Breaks::Once),
                refusals_right: keeps(Breaks::Refusals),
                record_complete: keeps(Breaks::Record),
                worst: own.iter().map(|finding| finding.severity).max(),
            }
        })
        .collect();
    Judgement {
        schedule: evidence.schedule.clone(),
        questions,
        findings,
        times: latency::times(evidence),
    }
}
