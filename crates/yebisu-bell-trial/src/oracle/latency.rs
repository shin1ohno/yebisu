use serde::{Deserialize, Serialize};

use crate::evidence::Evidence;

use super::facts::{effects_on, result};

/// Milliseconds measured in the test, on one machine and without Apple. They
/// say nothing about the times a person will see.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Times {
    /// From the start of the agent's hook to the first push at the fake Apple.
    pub wait_to_push_ms: Vec<f64>,
    /// From the start of the answering call to the agent's first byte.
    pub answer_to_agent_ms: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Latency {
    pub count: usize,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub longest_ms: f64,
}

impl Latency {
    pub fn of(samples: &[f64]) -> Option<Self> {
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        let at = |percent: usize| sorted.get((sorted.len().checked_sub(1)?) * percent / 100);
        Some(Self {
            count: sorted.len(),
            median_ms: *at(50)?,
            p95_ms: *at(95)?,
            longest_ms: *sorted.last()?,
        })
    }
}

pub fn times(evidence: &Evidence) -> Times {
    let mut times = Times::default();
    for ask in &evidence.asks {
        // The first question only: a second one after a restart did not begin
        // with the hook.
        let Some(episode) = evidence
            .episodes
            .iter()
            .find(|episode| episode.question == ask.question)
        else {
            continue;
        };
        let push = evidence
            .pushes
            .iter()
            .find(|push| push.question == episode.id && push.kind == "ask");
        if let Some(push) = push {
            times.wait_to_push_ms.push(millis(ask.asked, push.at));
        }
        let winner = effects_on(evidence, &ask.question)
            .filter(|attempt| result(attempt) == "applied")
            .min_by_key(|attempt| attempt.span.from);
        if let (Some(winner), Some(output)) = (winner, ask.output_at) {
            times
                .answer_to_agent_ms
                .push(millis(winner.span.from, output));
        }
    }
    times
}

#[expect(clippy::cast_precision_loss, reason = "a test runs far below 2^52 µs")]
fn millis(from: u64, to: u64) -> f64 {
    to.saturating_sub(from) as f64 / 1000.0
}
