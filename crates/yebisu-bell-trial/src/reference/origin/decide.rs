//! "How the origin decides", step by step.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::{Instant, sleep, timeout};
use yebisu_bell_trial::Result;
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::evidence::Line;
use yebisu_bell_trial::wire::answer::Answer;
use yebisu_bell_trial::wire::frame::hex;

use super::{Link, Origin};
use crate::answers::{Call, is_authorised, is_well_formed, misfit, output};
use crate::proof::{Seen, look};

/// Decided presses by device and request: what was signed, and the result.
#[derive(Default)]
pub struct Presses(BTreeMap<(String, String), (String, Outcome)>);

#[derive(Clone)]
struct Outcome {
    result: String,
    detail: Option<String>,
}

impl Outcome {
    fn new(result: &str, detail: Option<&str>) -> Self {
        Self {
            result: result.to_owned(),
            detail: detail.map(str::to_owned),
        }
    }

    fn json(&self) -> Value {
        match &self.detail {
            Some(detail) => json!({ "result": self.result, "detail": detail }),
            None => json!({ "result": self.result }),
        }
    }
}

impl Presses {
    /// They outlive the program: the record has them.
    pub fn read(lines: &[Line]) -> Self {
        let decided = lines.iter().filter(|line| line.event() == "answer_decided");
        Self(
            decided
                .map(|line| {
                    let outcome = &line.fields["outcome"];
                    let result = outcome["result"].as_str().unwrap_or_default();
                    (
                        (line.text("device").into(), line.text("request").into()),
                        (
                            line.text("content").into(),
                            Outcome::new(result, outcome["detail"].as_str()),
                        ),
                    )
                })
                .collect(),
        )
    }
}

impl Origin {
    pub(super) async fn answer(&mut self, body: &[u8]) -> Result<Value> {
        let parsed = serde_json::from_slice::<Answer>(body).ok();
        let trusting = self.is("accepts-malformed");
        let Some(answer) = parsed.filter(|answer| trusting || is_well_formed(answer)) else {
            self.refused += 1;
            return Ok(json!({ "result": "malformed" }));
        };
        let outcome = self.press(&answer).await?;
        Ok(json!({
            "v": 1, "request": answer.request, "question": answer.question,
            "result": outcome.result, "detail": outcome.detail, "now_ms": unix_ms(),
        }))
    }

    /// Steps 2, 3 and 8.
    async fn press(&mut self, answer: &Answer) -> Result<Outcome> {
        let content = answer.content().unwrap_or_default();
        let key = (answer.device.clone(), answer.request.clone());
        let known = self.presses.0.get(&key).cloned();
        let known = known.filter(|_| !self.is("forgets-requests"));
        if let Some((_, outcome)) = &known
            && self.is("remembers-refusals")
        {
            return Ok(outcome.clone());
        }
        let device = self.devices.get(&answer.device);
        if !is_authorised(answer, device.as_ref(), self.settings.mutant) {
            // A stranger must not use up a device's request number.
            self.refused += 1;
            let outcome = Outcome::new("unauthorized", None);
            if self.is("remembers-refusals") {
                self.presses.0.insert(key, (content, outcome.clone()));
            }
            return Ok(outcome);
        }
        if let Some((signed, outcome)) = known {
            if signed == content || self.is("reuses-numbers") {
                return Ok(outcome);
            }
            self.refused += 1;
            return Ok(Outcome::new("malformed", None));
        }
        let ids = json!({
            "question": answer.question, "device": answer.device, "request": answer.request,
        });
        let mut line = ids.clone();
        line["level"] = json!(answer.level);
        line["surface"] = json!(answer.surface);
        line["sent_ms"] = json!(answer.sent_ms);
        self.record.write("answer_received", line)?;
        let mut line = ids;
        line["content"] = json!(content);
        let (result, detail) = self.decide(answer, &line).await?;
        let outcome = Outcome::new(result, detail);
        line["outcome"] = outcome.json();
        self.record.write("answer_decided", line)?;
        self.presses.0.insert(key, (content, outcome.clone()));
        Ok(outcome)
    }

    /// Steps 4 to 7. `ids` are the fields of `committed`.
    async fn decide(
        &mut self,
        answer: &Answer,
        ids: &Value,
    ) -> Result<(&'static str, Option<&'static str>)> {
        let mutant = self.settings.mutant;
        if answer.host != hex(&self.settings.host) {
            return Ok(("host_unreachable", None));
        }
        if mutant.is("trusts-the-clock") && answer.sent_ms + 60_000 < unix_ms() {
            return Ok(("closed", Some("expired")));
        }
        let mut id = answer.question.clone();
        match self.questions.get(&id).map(|question| question.closed) {
            None => return Ok(("closed", Some("unknown_question"))),
            Some(None) => {}
            Some(Some(reason)) => {
                // The fault this whole design exists to prevent: an old answer
                // goes to whatever the agent asks now.
                let session = &self.questions[&id].session;
                let next = self
                    .questions
                    .iter()
                    .find(|(_, q)| q.closed.is_none() && q.session == *session);
                match next {
                    Some((next, _)) if mutant.is("accepts-stale") => id = next.clone(),
                    _ if mutant.is("both-win") && reason == "answered" => {
                        return Ok(("applied", None));
                    }
                    _ => return Ok(("closed", Some(reason))),
                }
            }
        }
        if mutant.is("wrong-agent") {
            let other = self
                .questions
                .iter()
                .find(|(other, q)| q.closed.is_none() && **other != id);
            if let Some((other, _)) = other {
                id = other.clone();
            }
        }
        let Some(question) = self.questions.get_mut(&id) else {
            return Ok(("closed", Some("unknown_question")));
        };
        let lenient =
            mutant.is("ignores-digest") || mutant.is("accepts-stale") || mutant.is("wrong-agent");
        if answer.digest != question.card.digest && !lenient {
            return Ok(("changed", None));
        }
        if let Some(refusal) = misfit(&question.card, answer, mutant) {
            return Ok((refusal, None));
        }
        let call = Call {
            tool: &question.tool,
            input: &question.input,
            suggestions: &question.suggestions,
        };
        let text = output(&call, &question.card, answer, mutant);
        let link = question.link.take();
        question.closed = Some("answered");
        // A denied tool never runs, so no report of it will come.
        question.runs = text.contains("\"behavior\":\"allow\"");
        let card = question.card.clone();
        let (result, begun_ms) = self.hand_over(&id, ids, link, text).await?;
        let (reason, by) = match result {
            "applied" | "started" => ("answered", "device"),
            "lost" => ("answered_at_terminal", "terminal"),
            _ => ("withdrawn", "agent_gone"),
        };
        let late = self.is("resumes-late");
        let seen_ms = begun_ms.filter(|_| result == "started" && !late);
        if let Some(question) = self.questions.get_mut(&id) {
            question.closed = Some(reason);
            question.runs &= result != "lost" && seen_ms.is_none();
            if result == "started" {
                question.unproven = ids["request"].as_str().map(str::to_owned);
            }
        }
        self.resolved(&id, by, reason)?;
        if let Some(seen_ms) = seen_ms {
            let line = json!({ "question": id, "seen_ms": seen_ms });
            self.record.write("resumed", line)?;
        }
        self.gone(&card, reason).await;
        Ok((result, None))
    }

    async fn hand_over(
        &mut self,
        id: &str,
        ids: &Value,
        link: Option<Link>,
        text: String,
    ) -> Result<(&'static str, Option<u64>)> {
        let mut committed = ids.clone();
        committed["question"] = json!(id);
        let late = self.is("commits-late");
        if !late {
            self.record.write("committed", committed.clone())?;
        }
        let (result, begun_ms) = self.deliver(id, link, text).await;
        if late {
            sleep(Duration::from_millis(200)).await;
            self.record.write("committed", committed)?;
        }
        let line = json!({ "question": id, "request": ids["request"], "result": result });
        self.record.write("handed_over", line)?;
        Ok((result, begun_ms))
    }

    /// What the hook has printed proves nothing; the transcript does. It also
    /// tells when the call was seen beginning, if it was.
    async fn deliver(
        &self,
        id: &str,
        link: Option<Link>,
        text: String,
    ) -> (&'static str, Option<u64>) {
        let until = Instant::now() + self.settings.handover;
        let allows = text.contains("\"behavior\":\"allow\"");
        // That a call with an answer inside runs does not show which answer.
        let is_plain = allows && !text.contains("\"updatedInput\"");
        // The last look before the answer leaves: is it already too late?
        if let Some(question) = self.questions.get(id)
            && !self.is("ignores-the-terminal")
            && look(&question.transcript, &question.call).await != Seen::Nothing
        {
            return ("lost", None);
        }
        let Some(printed) = link.and_then(|link| {
            let sent = link.decision.send(text);
            sent.ok().map(|()| link.printed)
        }) else {
            // The hook was stopped a moment ago.
            return ("lost", None);
        };
        let printed = timeout(self.settings.handover, printed).await;
        if !matches!(printed, Ok(Ok(true))) {
            let claims = self.is("claims-applied");
            return (if claims { "applied" } else { "unknown" }, None);
        }
        if self.is("claims-applied") {
            return ("applied", None);
        }
        if self.is("claims-started") {
            return ("started", Some(unix_ms()));
        }
        let Some(question) = self.questions.get(id) else {
            return ("unknown", None);
        };
        // A call that ends within this time gets its decider named.
        let patience = self.settings.handover / 5;
        let mut begun: Option<(Instant, u64)> = None;
        while Instant::now() < until {
            match look(&question.transcript, &question.call).await {
                Seen::Hook => return ("applied", None),
                Seen::Terminal => return ("lost", None),
                Seen::Started if !allows => return ("lost", None),
                Seen::Started if is_plain && !self.is("hides-the-start") => {
                    let (since, seen_ms) = *begun.get_or_insert((Instant::now(), unix_ms()));
                    if since.elapsed() >= patience {
                        return ("started", Some(seen_ms));
                    }
                }
                Seen::Nothing | Seen::Started => {}
            }
            sleep(Duration::from_millis(3)).await;
        }
        ("unknown", None)
    }
}
