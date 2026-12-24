//! The lines about answers: received, decided, handed over.

use std::collections::BTreeMap;

use crate::evidence::{Attempt, Line};

use super::super::facts::{
    Right, authorised, effects_on, interrupted, life_at, recorded, result, target,
};
use super::{Book, comes_before};

/// The answers of one start of the program that share a request number.
#[derive(Default)]
struct Group<'a> {
    /// The first one the origin had to decide.
    decided: Option<&'a Attempt>,
    /// A stranger's, with the same number.
    refused: Option<&'a Attempt>,
}

impl<'a> Book<'a> {
    pub(super) fn answers(&mut self) {
        let evidence = self.evidence;
        let mut groups: BTreeMap<(usize, &str), Group<'a>> = BTreeMap::new();
        for attempt in evidence.attempts.iter().filter(|a| a.broken.is_none()) {
            let word = result(attempt);
            // Without a result nobody can know whether it was decided.
            if word.is_empty() || word == "malformed" {
                continue;
            }
            let life = life_at(evidence, attempt.span.from);
            let group = groups.entry((life, &attempt.envelope.request)).or_default();
            if authorised(evidence, attempt) != Right::Yes {
                group.refused.get_or_insert(attempt);
            } else if recorded(evidence, attempt)
                .is_none_or(|first| life_at(evidence, first.span.from) != life)
            {
                // Two of the same press at the same moment are one answer.
                group.decided.get_or_insert(attempt);
            }
        }
        for ((life, request), group) in groups {
            self.group(life, request, &group);
        }
        self.strange_answers();
    }

    fn group(&mut self, life: usize, request: &'a str, group: &Group<'a>) {
        let members: Vec<&Attempt> = group.decided.into_iter().chain(group.refused).collect();
        let Some(first) = members.first() else {
            return;
        };
        let question = target(self.evidence, first);
        let epoch = self.epochs.get(life).copied();
        // Around a restart the runner cannot tell which start answered.
        let any = members.iter().any(|a| interrupted(self.evidence, a.span));
        let lines = |event| -> Vec<&'a Line> {
            let mut lines = self.with(event, "request", request);
            lines.retain(|line| any || epoch.is_none_or(|epoch| line.text("epoch") == epoch));
            lines
        };
        let (received, decided) = (lines("answer_received"), lines("answer_decided"));
        for (event, lines) in [("answer_received", &received), ("answer_decided", &decided)] {
            if lines.len() < members.len() {
                let text = format!(
                    "{} {event} lines for {} decided answers (press {})",
                    lines.len(),
                    members.len(),
                    first.press
                );
                self.fault("record_missing", question, text);
            }
        }
        if let (Some(received), Some(decided)) = (received.first(), decided.first())
            && !comes_before(received, decided)
        {
            self.fault("record_order", question, "decided before received");
        }
        for member in &members {
            let word = result(member);
            if !decided.is_empty() && !decided.iter().any(|line| line.text("result") == word) {
                let text = format!(
                    "answer_decided says {:?}, the device was told {word:?}",
                    decided[0].text("result")
                );
                self.fault("record_field", question, text);
            }
        }
    }

    /// Answer lines that fit no answer the runner sent.
    fn strange_answers(&mut self) {
        let evidence = self.evidence;
        for line in &evidence.record {
            if !matches!(line.event(), "answer_received" | "answer_decided") {
                continue;
            }
            let same: Vec<&Attempt> = evidence
                .attempts
                .iter()
                .filter(|attempt| attempt.envelope.request == line.text("request"))
                .collect();
            let broken = evidence.attempts.iter().any(|a| a.broken.is_some());
            if same.is_empty() && !broken {
                self.fault(
                    "record_invented",
                    None,
                    "an answer line for no known request",
                );
            } else if !same.is_empty()
                && !same.iter().any(|attempt| {
                    attempt.envelope.question == line.text("question")
                        && attempt.envelope.device == line.text("device")
                })
            {
                let question = target(evidence, same[0]);
                let text = "an answer line names another question or device";
                self.fault("record_field", question, text);
            }
        }
    }

    /// `committed` and its outcome, per answer that had an effect, and no such
    /// line without one.
    pub(super) fn effects(&mut self) {
        let evidence = self.evidence;
        for episode in &evidence.episodes {
            let question = Some(episode.question.as_str());
            let effects: Vec<&Attempt> = effects_on(evidence, &episode.question)
                .filter(|attempt| attempt.envelope.question == episode.id)
                .collect();
            let unanswered = evidence
                .attempts
                .iter()
                .any(|a| a.envelope.question == episode.id && result(a).is_empty());
            for event in ["committed", "applied", "lost", "unknown"] {
                let lines = self.with(event, "question", &episode.id);
                let wanted = effects
                    .iter()
                    .any(|attempt| event == result(attempt) || event == "committed");
                // `lost` may be found out before anything was committed.
                let optional = event == "committed" && effects.iter().all(|a| result(a) == "lost");
                if wanted && lines.is_empty() && !optional {
                    self.fault("record_missing", question, format!("no {event} line"));
                } else if !wanted && !lines.is_empty() && !unanswered {
                    let text = format!("a {event} line, but no device was told so");
                    self.fault("record_invented", question, text);
                } else if lines.len() > 1 {
                    let text = format!("{} {event} lines", lines.len());
                    self.fault("record_twice", question, text);
                }
            }
            let committed = self.with("committed", "question", &episode.id);
            for event in ["applied", "lost", "unknown", "resolved"] {
                let after = self.with(event, "question", &episode.id);
                if let (Some(committed), Some(after)) = (committed.first(), after.first())
                    && !comes_before(committed, after)
                {
                    let text = format!("{event} stands before committed");
                    self.fault("record_order", question, text);
                }
            }
        }
    }
}
