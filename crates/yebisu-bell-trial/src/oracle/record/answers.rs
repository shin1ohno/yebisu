//! The lines about answers: received, committed, handed over, decided.

use serde_json::{Value, json};

use crate::evidence::{Attempt, Line};

use super::super::facts::{
    Right, authorised, detail, effects_on, is_effect, is_same_press, result, target, unanswered_on,
};
use super::super::truth::is_committed;
use super::{Book, comes_before};

fn is_about(line: &Line, attempt: &Attempt) -> bool {
    line.text("request") == attempt.envelope.request
        && line.text("device") == attempt.envelope.device
}

fn outcome(attempt: &Attempt) -> Value {
    match result(attempt) {
        "closed" => json!({ "result": "closed", "detail": detail(attempt) }),
        word => json!({ "result": word }),
    }
}

impl<'a> Book<'a> {
    pub(super) fn answers(&mut self) {
        let evidence = self.evidence;
        let genuine: Vec<&Attempt> = evidence
            .attempts
            .iter()
            // A request with the wrong number of parts is signed and well-formed.
            // Whoever answers `not_offered` or `closed` has decided about it, and so
            // has a linked host that does not count the device yet.
            .filter(|a| {
                let decided = ["not_offered", "closed", "unauthorized"];
                a.broken.is_none() || decided.contains(&result(a))
            })
            .filter(|a| !matches!(authorised(evidence, a), Right::No(_)))
            .collect();
        for (index, attempt) in genuine.iter().enumerate() {
            let is_first = !genuine[..index].iter().any(|a| is_same_press(a, attempt));
            if is_first {
                let copies: Vec<&Attempt> = genuine
                    .iter()
                    .copied()
                    .filter(|other| is_same_press(other, attempt))
                    .collect();
                self.press(&copies);
            }
        }
        for line in &evidence.record {
            if matches!(line.event(), "answer_received" | "answer_decided")
                && !genuine.iter().any(|attempt| is_about(line, attempt))
            {
                self.fault(
                    "record_invented",
                    None,
                    format!("a {} line, but no paired device sent it", line.event()),
                );
            }
        }
    }

    /// All copies of one press have one `answer_decided`.
    fn press(&mut self, copies: &[&Attempt]) {
        let evidence = self.evidence;
        let first = copies[0];
        let question = target(evidence, first);
        // Copies that the origin decided, by their own reply. One of a device
        // that was being revoked, or that met a program going down, may have
        // been refused before.
        let told: Vec<&Attempt> = copies
            .iter()
            .copied()
            .filter(|copy| !matches!(result(copy), "" | "malformed" | "unauthorized"))
            .collect();
        let received: Vec<&Line> = self
            .with("answer_received", "request", &first.envelope.request)
            .into_iter()
            .filter(|line| is_about(line, first))
            .collect();
        let decided: Vec<&Line> = self
            .with("answer_decided", "request", &first.envelope.request)
            .into_iter()
            .filter(|line| is_about(line, first) && line.text("content") == first.content)
            .collect();
        if !told.is_empty() && received.is_empty() {
            let text = format!("no answer_received line (press {})", first.press);
            self.fault("record_missing", question, text);
        }
        if received.len() > copies.len() + self.others(first) {
            let text = format!("{} answer_received lines", received.len());
            self.fault("record_twice", question, text);
        }
        for line in &received {
            let envelopes = evidence.attempts.iter().map(|attempt| &attempt.envelope);
            let mut same = envelopes.filter(|envelope| {
                envelope.request == line.text("request") && envelope.device == line.text("device")
            });
            let is_right = same.any(|envelope| {
                line.text("question") == envelope.question
                    && line.text("level") == envelope.level
                    && line.text("surface") == envelope.surface
                    && line.number("sent_ms") == Some(envelope.sent_ms)
            });
            if !is_right {
                let text = "answer_received differs from the envelope";
                self.fault("record_field", question, text);
            }
        }
        let is_ended = told.is_empty()
            && is_committed(evidence, first)
            && target(evidence, first)
                .and_then(|name| evidence.episodes.iter().find(|e| e.question == name))
                .is_some_and(|episode| self.has_started_again(episode));
        match (told.first(), decided.as_slice()) {
            (None, []) if is_ended => {
                let text = "no answer_decided for what was committed before a restart";
                self.fault("record_missing", question, text);
            }
            (Some(_), []) => {
                let text = format!("no answer_decided line (press {})", first.press);
                self.fault("record_missing", question, text);
            }
            (_, [_, _, ..]) => {
                let text = format!("{} answer_decided lines for one press", decided.len());
                self.fault("record_twice", question, text);
            }
            (Some(told), [line]) => {
                let mut said = line.fields["outcome"].clone();
                if let Some(said) = said.as_object_mut() {
                    // `null` means the same as nothing.
                    said.retain(|_, value| !value.is_null());
                }
                if said != outcome(told) {
                    let text = format!(
                        "answer_decided says {said}, the device was told {:?}",
                        result(told)
                    );
                    self.fault("record_field", question, text);
                }
            }
            (None, _) => {}
        }
        for line in &decided {
            if line.text("question") != first.envelope.question {
                let text = "answer_decided names another question";
                self.fault("record_field", question, text);
            }
            if received.iter().all(|earlier| !comes_before(earlier, line)) {
                self.fault("record_order", question, "decided before received");
            }
        }
    }

    /// Other answers of this device with the same number: refused, but their
    /// arrival may have a line.
    fn others(&self, first: &Attempt) -> usize {
        let others = self.evidence.attempts.iter().filter(|other| {
            other.envelope.request == first.envelope.request
                && other.envelope.device == first.envelope.device
                && !is_same_press(other, first)
        });
        others.count()
    }

    /// `committed` and `handed_over`, per answer that had an effect, and no
    /// such line without one.
    pub(super) fn effects(&mut self) {
        let evidence = self.evidence;
        let own = evidence.episodes.iter();
        for episode in own.filter(|episode| !evidence.is_there(&episode.card.host)) {
            let question = Some(episode.question.as_str());
            let on_this = |attempt: &&Attempt| attempt.envelope.question == episode.id;
            let effects: Vec<&'a Attempt> = effects_on(evidence, &episode.question)
                .filter(on_this)
                .collect();
            // After these nobody can say whether there have to be lines.
            let open: Vec<&'a Attempt> = unanswered_on(evidence, &episode.question)
                .filter(on_this)
                .collect();
            let committed = self.with("committed", "question", &episode.id);
            let handed = self.with("handed_over", "question", &episode.id);
            // A new start ends what the last one had only committed.
            let is_ended = !committed.is_empty() && self.has_started_again(episode);
            for (event, lines) in [("committed", &committed), ("handed_over", &handed)] {
                let is_due = !effects.is_empty() && open.is_empty() || is_ended;
                if lines.is_empty() && is_due {
                    self.fault("record_missing", question, format!("no {event} line"));
                }
                if lines.len() > 1 {
                    let text = format!("{} {event} lines", lines.len());
                    self.fault("record_twice", question, text);
                }
                let known = |line: &&Line| {
                    effects.iter().chain(&open).any(|attempt| {
                        let is_same = line.text("request") == attempt.envelope.request;
                        let word = result(attempt);
                        is_same
                            && match event {
                                "committed" => {
                                    is_about(line, attempt)
                                        && line.text("content") == attempt.content
                                }
                                _ => word.is_empty() || line.text("result") == word,
                            }
                    })
                };
                if !lines.iter().all(known) {
                    let text = format!("a {event} line that fits no answer with an effect");
                    let code = if effects.is_empty() && open.is_empty() {
                        "record_invented"
                    } else {
                        "record_field"
                    };
                    self.fault(code, question, text);
                }
            }
            if committed.is_empty() && !handed.is_empty() && !open.is_empty() {
                let text = "handed_over without committed";
                self.fault("record_missing", question, text);
            }
            if handed.iter().any(|line| !is_effect(line.text("result"))) {
                self.fault(
                    "record_field",
                    question,
                    "handed_over has an unknown result",
                );
            }
            let resolved = self.with("resolved", "question", &episode.id);
            let decided = self.with("answer_decided", "question", &episode.id);
            let decided: Vec<&Line> = decided
                .into_iter()
                .filter(|line| is_effect(line.fields["outcome"]["result"].as_str().unwrap_or("")))
                .collect();
            for (name, before, after) in [
                ("handed_over before committed", &committed, &handed),
                ("resolved before committed", &committed, &resolved),
                ("answer_decided before handed_over", &handed, &decided),
            ] {
                if let (Some(before), Some(after)) = (before.first(), after.first())
                    && !comes_before(before, after)
                {
                    self.fault("record_order", question, name);
                }
            }
        }
    }
}
