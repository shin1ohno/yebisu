//! `push_sent` and `push_result` against Apple's own log.

use std::collections::BTreeSet;

use crate::evidence::{Episode, Line, PushFacts};
use crate::schedule::Kind;

use super::super::facts::{episode, is_due};
use super::Book;
use super::times::{ms, slack};

/// Milliseconds that a program may need besides Apple, on a busy machine.
const SLOW: u64 = 8_000;

/// The words of `status` and `reason` for what Apple answered.
fn fits(line: &Line, push: &PushFacts) -> bool {
    let (status, reason) = (line.text("status"), line.text("reason"));
    let is_told = reason == push.reason || push.reason.is_empty();
    match push.status {
        200 => status == "accepted" && line.fields["reason"].is_null(),
        410 => status == "gone" && is_told,
        429 => status == "limited" && is_told,
        // Whether Apple's own trouble counts as an answer is left open.
        500.. => matches!(status, "rejected" | "limited" | "unreachable") && is_told,
        0 => status == "unreachable" && !reason.is_empty(),
        _ => matches!(status, "rejected" | "gone") && is_told,
    }
}

/// What the program says when no request left, or nothing came back.
fn is_silent(line: &Line) -> bool {
    matches!(line.text("status"), "unreachable" | "skipped")
}

impl<'a> Book<'a> {
    pub(super) fn pushes(&mut self) {
        let evidence = self.evidence;
        let mut numbers: BTreeSet<&str> = BTreeSet::new();
        let lines = evidence.record.iter();
        numbers.extend(
            lines
                .filter(|line| matches!(line.event(), "push_sent" | "push_result"))
                .map(|line| line.text("push")),
        );
        numbers.extend(evidence.pushes.iter().map(|push| push.push.as_str()));
        for number in numbers.into_iter().filter(|number| !number.is_empty()) {
            self.push(number);
        }
        for episode in &evidence.episodes {
            self.without_token(episode);
        }
    }

    /// Lines of one event about one push, by attempt.
    fn attempts(&self, event: &str, number: &str) -> Vec<&'a Line> {
        let mut lines = self.with(event, "push", number);
        lines.sort_by_key(|line| line.number("attempt"));
        lines
    }

    fn push(&mut self, number: &str) {
        let evidence = self.evidence;
        let requests: Vec<&PushFacts> = evidence
            .pushes
            .iter()
            .filter(|push| push.push == number)
            .collect();
        let sent = self.attempts("push_sent", number);
        let results = self.attempts("push_result", number);
        let named = requests
            .first()
            .map(|push| push.question.as_str())
            .or_else(|| sent.first().map(|line| line.text("question")))
            .unwrap_or_default();
        let question = episode(evidence, named).map(|episode| episode.question.as_str());
        if sent.is_empty() && !requests.is_empty() || sent.len() < requests.len() {
            let text = format!(
                "{} push_sent lines for {} requests",
                sent.len(),
                requests.len()
            );
            self.fault("record_missing", question, text);
            return;
        }
        for (event, lines) in [("push_sent", &sent), ("push_result", &results)] {
            let attempts: BTreeSet<Option<u64>> =
                lines.iter().map(|line| line.number("attempt")).collect();
            if attempts.len() != lines.len() {
                self.fault("record_twice", question, format!("a second {event} line"));
                return;
            }
        }
        if let Some(line) = results.iter().find(|result| {
            !sent
                .iter()
                .any(|sent| sent.number("attempt") == result.number("attempt"))
        }) {
            let text = format!("push_result {} without push_sent", line.text("status"));
            self.fault("record_invented", question, text);
            return;
        }
        self.same_push(&requests, &sent, &results, question);
        if sent.iter().any(|line| line.number("attempt") == Some(0)) {
            self.unsent(&requests, &sent, &results, question);
        } else {
            self.sent(&requests, &sent, &results, question);
        }
    }

    /// All lines of one number speak of one push.
    fn same_push(
        &mut self,
        requests: &[&PushFacts],
        sent: &[&Line],
        results: &[&Line],
        question: Option<&str>,
    ) {
        let evidence = self.evidence;
        let Some(first) = sent.first() else {
            return;
        };
        let devices = sent.iter().chain(results).map(|line| line.text("device"));
        let one_device = devices.collect::<BTreeSet<_>>().len() == 1;
        let one_text = sent.iter().all(|line| {
            line.text("question") == first.text("question")
                && line.text("purpose") == first.text("purpose")
        });
        let is_apples = requests.first().is_none_or(|push| {
            let device = evidence.devices.iter().find(|d| d.name == push.device);
            device.is_some_and(|device| device.id == first.text("device"))
                && first.text("question") == push.question
                && first.text("purpose") == push.kind
        });
        if !one_device || !one_text || !is_apples {
            let text = "a push line names another device, question or purpose";
            self.fault("record_field", question, text);
        }
        // No device of a trial registers a token for activities.
        if !matches!(first.text("purpose"), "ask" | "gone") {
            self.fault("record_field", question, "push_sent: unknown purpose");
        }
    }

    /// Attempts that may have reached Apple, from 1.
    fn sent(
        &mut self,
        requests: &[&PushFacts],
        sent: &[&Line],
        results: &[&Line],
        question: Option<&str>,
    ) {
        let numbers = sent.iter().filter_map(|line| line.number("attempt"));
        if !numbers.eq((1..).take(sent.len())) {
            let text = "push_sent: the attempts do not count from 1";
            self.fault("record_field", question, text);
        }
        // Of more attempts than requests, some never arrived. Their results
        // say so.
        let mut lost = sent.len() - requests.len();
        let mut waiting = requests.iter().peekable();
        for line in sent {
            let result = results
                .iter()
                .find(|result| result.number("attempt") == line.number("attempt"));
            let seen = waiting.peek().is_some_and(|push| push.status == 0);
            if lost > 0 && result.is_none_or(|result| is_silent(result)) && !seen {
                lost -= 1;
                if result.is_none() && self.is_line_due(line) {
                    let text = "no push_result for an attempt Apple never saw";
                    self.fault("record_missing", question, text);
                }
                continue;
            }
            let Some(push) = waiting.next() else {
                let text = "push lines for a request Apple never got";
                self.fault("record_invented", question, text);
                return;
            };
            match result {
                None if push.done && is_due(self.evidence, push.answered_at) => {
                    let text = "no push_result for a request Apple answered";
                    self.fault("record_missing", question, text);
                }
                Some(result) if !fits(result, push) => {
                    let text = format!(
                        "push_result says {} ({}), Apple said {} {}",
                        result.text("status"),
                        result.fields["reason"],
                        push.status,
                        push.reason
                    );
                    self.fault("record_field", question, text);
                }
                Some(result) => {
                    let apple = push.answered_at.saturating_sub(push.at) / 1000;
                    let is_right = |took| (apple..apple + SLOW).contains(&(took + 5));
                    if !result.number("took_ms").is_some_and(is_right) {
                        let text = "push_result: took_ms is not how long Apple took";
                        self.fault("record_field", question, text);
                    }
                }
                None => {}
            }
        }
    }

    fn is_line_due(&self, line: &Line) -> bool {
        let at = line.number("at_ms").unwrap_or_default();
        let (base, moved) = (self.evidence.base_ms, self.evidence.clock_moved_ms);
        [at.saturating_sub(moved), at.saturating_add(moved)]
            .iter()
            .all(|at| is_due(self.evidence, at.saturating_sub(base).saturating_mul(1000)))
    }

    /// `attempt` 0: nothing left the hub, and the result says why.
    fn unsent(
        &mut self,
        requests: &[&PushFacts],
        sent: &[&Line],
        results: &[&Line],
        question: Option<&str>,
    ) {
        if !requests.is_empty() || sent.len() != 1 {
            let text = "attempt 0, but the push was sent";
            self.fault("record_field", question, text);
            return;
        }
        let Some(result) = results.first() else {
            if self.is_line_due(sent[0]) {
                self.fault("record_missing", question, "no push_result for attempt 0");
            }
            return;
        };
        let reasons: &[&str] = match result.text("status") {
            "gone" => &["no_token", "token_gone"],
            "limited" => &["queue_full"],
            "skipped" => &["closed", "replaces"],
            _ => &[],
        };
        let reason = result.text("reason");
        if !reasons.contains(&reason) {
            let text = format!("attempt 0 with {} {reason:?}", result.text("status"));
            self.fault("record_field", question, text);
        }
        let device = super::super::facts::device(self.evidence, sent[0].text("device"));
        if reason == "no_token" && device.is_some_and(|device| device.push_since.is_some()) {
            let at = sent[0].number("at_ms").unwrap_or_default();
            let since = device
                .and_then(|device| device.push_since)
                .unwrap_or_default();
            if at > ms(self.evidence, since) + slack(self.evidence) {
                let text = "no_token for a device that has registered one";
                self.fault("record_field", question, text);
            }
        }
    }

    /// A phone that cannot be told is a gap in the owner's week, so it has to
    /// be visible for each question.
    fn without_token(&mut self, episode: &'a Episode) {
        let evidence = self.evidence;
        for device in &evidence.devices {
            let is_silent = device.push_since.is_none()
                && !device.id.is_empty()
                && device.kind != Kind::Watch
                && device.paired.to < episode.seen
                && device
                    .revoked
                    .is_none_or(|revoked| revoked.from > episode.seen);
            if !is_silent || !is_due(evidence, episode.seen) {
                continue;
            }
            let said = self.with("push_sent", "question", &episode.id);
            let said = said.iter().any(|sent| {
                sent.text("device") == device.id
                    && sent.text("purpose") == "ask"
                    && self
                        .with("push_result", "push", sent.text("push"))
                        .iter()
                        .any(|result| result.text("reason") == "no_token")
            });
            if !said {
                let text = format!("nothing says that {} has no push token", device.name);
                self.fault("record_missing", Some(&episode.question), text);
            }
        }
    }
}
