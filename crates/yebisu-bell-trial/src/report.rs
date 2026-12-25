//! What people and programs get to read about a run.

use std::fmt::Write as _;
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::evidence::Severity;
use crate::oracle::{Latency, QuestionVerdict, Times};
use crate::trial::Run;
use crate::wire::frame::{hex, sha256};

#[derive(Default)]
pub struct Counts {
    pub pass: usize,
    pub fault: usize,
    pub wrong: usize,
    /// Schedules that could not be carried out.
    pub broken: usize,
    pub questions: usize,
    pub answers: usize,
}

impl Counts {
    pub fn of(runs: &[Run]) -> Self {
        let mut counts = Self::default();
        for run in runs {
            match &run.outcome {
                Err(_) => counts.broken += 1,
                Ok((judgement, _)) => {
                    match judgement.worst() {
                        None => counts.pass += 1,
                        Some(Severity::Wrong) => counts.wrong += 1,
                        Some(_) => counts.fault += 1,
                    }
                    counts.questions += judgement.questions.len();
                    counts.answers += judgement
                        .questions
                        .iter()
                        .map(|question| question.answers)
                        .sum::<usize>();
                }
            }
        }
        counts
    }

    /// 2: an answer had an effect it must not have. 1: a fault without a wrong
    /// answer. 3: a schedule could not be carried out, so nothing is proven.
    pub fn exit(&self) -> u8 {
        match self {
            Self { wrong: 1.., .. } => 2,
            Self { broken: 1.., .. } => 3,
            Self { fault: 1.., .. } => 1,
            _ => 0,
        }
    }

    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(self.exit())
    }

    fn line(&self) -> String {
        let Self {
            pass,
            fault,
            wrong,
            broken,
            questions,
            answers,
        } = self;
        format!(
            "pass {pass}, fault {fault}, wrong {wrong}, could not run {broken}; \
             {questions} questions, {answers} answers"
        )
    }
}

fn all_times(runs: &[Run]) -> Times {
    let mut times = Times::default();
    for (judgement, _) in runs.iter().filter_map(|run| run.outcome.as_ref().ok()) {
        times
            .wait_to_push_ms
            .extend(&judgement.times.wait_to_push_ms);
        times
            .answer_to_agent_ms
            .extend(&judgement.times.answer_to_agent_ms);
    }
    times
}

const LABEL: &str = "test numbers of this machine, not real use";

fn time_lines(runs: &[Run]) -> String {
    let times = all_times(runs);
    let mut text = String::new();
    for (name, samples) in [
        ("wait to push", &times.wait_to_push_ms),
        ("answer to agent", &times.answer_to_agent_ms),
    ] {
        if let Some(latency) = Latency::of(samples) {
            let _ = writeln!(
                text,
                "{name}: median {:.0} ms, p95 {:.0} ms, longest {:.0} ms, n {} ({LABEL})",
                latency.median_ms, latency.p95_ms, latency.longest_ms, latency.count
            );
        }
    }
    text
}

fn verdict_line(verdict: &QuestionVerdict) -> String {
    let QuestionVerdict {
        question,
        ended,
        answers,
        refused,
        ..
    } = verdict;
    let word = match verdict.worst {
        None => "right",
        Some(Severity::Wrong) => "WRONG",
        Some(_) => "fault",
    };
    let mut line = format!("{question}: {word}; {ended}; {answers} answers, {refused} refused");
    for (holds, broken) in [
        (verdict.right_agent, "wrong agent"),
        (verdict.right_answer, "wrong answer"),
        (verdict.at_most_once, "more than once"),
        (verdict.refusals_right, "refusals wrong"),
        (verdict.record_complete, "record incomplete"),
    ] {
        if !holds {
            line.push_str("; ");
            line.push_str(broken);
        }
    }
    line
}

pub fn text(runs: &[Run]) -> String {
    let mut text = String::new();
    for run in runs {
        match &run.outcome {
            Err(error) => {
                let mut reason = error.to_string();
                let mut source = std::error::Error::source(error);
                while let Some(inner) = source {
                    let _ = write!(reason, ": {inner}");
                    source = inner.source();
                }
                let _ = writeln!(text, "COULD NOT RUN  {}: {reason}", run.name);
            }
            Ok((judgement, _)) => {
                let word = match judgement.worst() {
                    None => "PASS ",
                    Some(Severity::Wrong) => "WRONG",
                    Some(_) => "FAULT",
                };
                let _ = writeln!(text, "{word}  {}", run.name);
                for verdict in &judgement.questions {
                    let _ = writeln!(text, "    {}", verdict_line(verdict));
                }
                for finding in &judgement.findings {
                    let _ = writeln!(
                        text,
                        "    [{}] {}{}: {}",
                        match finding.severity {
                            Severity::Note => "note",
                            Severity::Fault => "fault",
                            Severity::Wrong => "WRONG",
                        },
                        finding.code,
                        finding
                            .question
                            .as_ref()
                            .map(|question| format!(" ({question})"))
                            .unwrap_or_default(),
                        finding.text
                    );
                }
            }
        }
    }
    let _ = writeln!(text, "{}", Counts::of(runs).line());
    text + &time_lines(runs)
}

pub fn json(runs: &[Run]) -> Value {
    let counts = Counts::of(runs);
    let times = all_times(runs);
    json!({
        "v": 1,
        "exit": counts.exit(),
        "pass": counts.pass, "fault": counts.fault, "wrong": counts.wrong,
        "could_not_run": counts.broken,
        "questions": counts.questions, "answers": counts.answers,
        "times": {
            "label": LABEL,
            "wait_to_push": Latency::of(&times.wait_to_push_ms),
            "answer_to_agent": Latency::of(&times.answer_to_agent_ms),
        },
        "schedules": runs.iter().map(|run| match &run.outcome {
            Ok((judgement, _)) => json!(judgement),
            Err(error) => json!({ "schedule": run.name, "error": error.to_string() }),
        }).collect::<Vec<_>>(),
    })
}

/// All that may be said about sealed schedules: counts, and a commitment that
/// lets anyone check later that the seed was not changed.
pub fn sealed(runs: &[Run], seed: &str) -> String {
    format!(
        "sealed: {}\ncommitment: sha256 {}\n{}",
        Counts::of(runs).line(),
        commitment(seed),
        time_lines(runs)
    )
}

pub fn commitment(seed: &str) -> String {
    hex(&sha256(seed.as_bytes()))
}
