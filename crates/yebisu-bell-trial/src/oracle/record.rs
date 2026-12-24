//! Compares the host record, line by line, with what really happened. A line
//! that is missing, invented or wrong is a fault: the owner's week of real use
//! will be judged by these lines alone.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::evidence::{Episode, Evidence, Finding, Line, PushFacts, Span};
use crate::schedule::Stop;
use crate::wire::frame::unhex;

use super::closing::{closers, first};
use super::facts::{device, life_at};

mod answers;

const EVENTS: [&str; 17] = [
    "wait",
    "push_sent",
    "push_result",
    "answer_received",
    "answer_decided",
    "committed",
    "applied",
    "lost",
    "unknown",
    "resolved",
    "resumed",
    "receipt",
    "device_paired",
    "device_revoked",
    "start",
    "stop",
    "gap",
];

struct Book<'a> {
    evidence: &'a Evidence,
    findings: &'a mut Vec<Finding>,
    /// The epoch of each start of the program; empty when they do not match.
    epochs: Vec<&'a str>,
}

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    let mut book = Book {
        evidence,
        findings,
        epochs: Vec::new(),
    };
    book.lines();
    book.lives();
    for episode in &evidence.episodes {
        book.question(episode);
    }
    for push in &evidence.pushes {
        book.push(push);
    }
    book.answers();
    book.effects();
    book.receipts();
    book.devices();
    book.invented();
}

impl<'a> Book<'a> {
    fn fault(&mut self, code: &str, question: Option<&str>, text: impl Into<String>) {
        self.findings.push(Finding::fault(code, question, text));
    }

    fn with(&self, event: &'a str, name: &'a str, id: &'a str) -> Vec<&'a Line> {
        self.evidence
            .record
            .iter()
            .filter(|line| line.event() == event && line.text(name) == id)
            .collect()
    }

    /// Exactly one line; says so when there is none or more than one.
    fn single(
        &mut self,
        event: &'a str,
        name: &'a str,
        id: &'a str,
        question: Option<&str>,
    ) -> Option<&'a Line> {
        let found = self.with(event, name, id);
        match found.as_slice() {
            [line] => Some(line),
            [] => {
                self.fault("record_missing", question, format!("no {event} line"));
                None
            }
            [line, ..] => {
                let text = format!("{} {event} lines instead of one", found.len());
                self.fault("record_twice", question, text);
                Some(line)
            }
        }
    }

    /// Form, order and secrecy of all lines.
    fn lines(&mut self) {
        let evidence = self.evidence;
        let mut last: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        for line in &evidence.record {
            let place = format!("{}:{}", line.file, line.number);
            let epoch = line.text("epoch");
            let numbers = (line.number("seq"), line.number("mono_ms"));
            let (Some(seq), Some(mono)) = numbers else {
                self.fault(
                    "record_shape",
                    None,
                    format!("{place} lacks seq or mono_ms"),
                );
                continue;
            };
            if line.number("at_ms").is_none() || unhex::<16>(epoch).is_none() {
                self.fault(
                    "record_shape",
                    None,
                    format!("{place} lacks at_ms or epoch"),
                );
            }
            if !EVENTS.contains(&line.event()) {
                let text = format!("{place} has an event the contract does not name");
                self.findings
                    .push(Finding::note("record_event", None, text));
            }
            if let Some((before, mono_before)) = last.insert(epoch, (seq, mono)) {
                if seq != before + 1 {
                    let text = format!("{place}: seq {seq} follows {before}");
                    self.fault("record_order", None, text);
                }
                if mono < mono_before {
                    let text = format!("{place}: the monotonic clock went back");
                    self.fault("record_order", None, text);
                }
            }
            let text = line.fields.to_string();
            if evidence.marks.iter().any(|mark| text.contains(mark)) {
                let text = format!("{place} contains text of a question or an answer");
                self.fault("record_leak", None, text);
            }
        }
    }

    /// One epoch per start of the program, each with its `start` and `stop`.
    fn lives(&mut self) {
        let mut epochs: Vec<&'a str> = Vec::new();
        for line in &self.evidence.record {
            if !epochs.contains(&line.text("epoch")) {
                epochs.push(line.text("epoch"));
            }
        }
        if epochs.len() != self.evidence.lives.len() {
            let text = format!(
                "{} epochs for {} starts of the program",
                epochs.len(),
                self.evidence.lives.len()
            );
            self.fault("record_epoch", None, text);
            return;
        }
        // Files need not sort by time.
        let begin = |epoch: &str| {
            let lines = self.evidence.record.iter();
            let times = lines.filter(|line| line.text("epoch") == epoch);
            times.filter_map(|line| line.number("at_ms")).min()
        };
        epochs.sort_by_key(|epoch| begin(epoch));
        self.epochs.clone_from(&epochs);
        for (epoch, life) in epochs.iter().zip(&self.evidence.lives) {
            let has = |event: &str| {
                self.evidence
                    .record
                    .iter()
                    .any(|line| line.text("epoch") == *epoch && line.event() == event)
            };
            let (start, stop) = (has("start"), has("stop"));
            if !start {
                self.fault("record_missing", None, "no start line for an epoch");
            }
            if matches!(life.stop, Some((Stop::Terminate, _))) && !stop {
                self.fault("record_missing", None, "no stop line for a clean end");
            }
        }
    }

    fn question(&mut self, episode: &'a Episode) {
        let question = Some(episode.question.as_str());
        let wait = self.single("wait", "question", &episode.id, question);
        if let Some(wait) = wait {
            if wait.text("source").is_empty() || wait.number("detected_ms").is_none() {
                self.fault("record_field", question, "wait lacks source or detected_ms");
            }
            let sent = self.with("push_sent", "question", &episode.id);
            if sent.first().is_some_and(|sent| !comes_before(wait, sent)) {
                self.fault("record_order", question, "a push was sent before wait");
            }
        }
        let Some(resolved) = self.single("resolved", "question", &episode.id, question) else {
            return;
        };
        let closers = closers(self.evidence, episode);
        let allowed: Vec<&str> = first(&closers)
            .iter()
            .flat_map(|closer| closer.resolved_by())
            .copied()
            .collect();
        let by: String = resolved
            .text("by")
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        if !allowed.contains(&by.as_str()) {
            let text = format!("resolved by {by:?}, expected one of {allowed:?}");
            self.fault("record_field", question, text);
        }
        self.resumed(episode);
    }

    fn resumed(&mut self, episode: &'a Episode) {
        if due_resumes(self.evidence).any(|due| due.id == episode.id) {
            self.single("resumed", "question", &episode.id, Some(&episode.question));
        }
    }

    /// Every request Apple saw stands in the record with Apple's answer.
    fn push(&mut self, push: &'a PushFacts) {
        let evidence = self.evidence;
        if push.push.is_empty() {
            return;
        }
        let same: Vec<&PushFacts> = evidence
            .pushes
            .iter()
            .filter(|other| other.push == push.push)
            .collect();
        if !std::ptr::eq(same[0], push) {
            // Attempts of one push are compared together, at the first.
            return;
        }
        let question = super::facts::episode(evidence, &push.question)
            .map(|episode| episode.question.as_str());
        let sent = self.with("push_sent", "push", &push.push);
        let results = self.with("push_result", "push", &push.push);
        if sent.len() < same.len() {
            let text = format!("{} push_sent lines for {} requests", sent.len(), same.len());
            self.fault("record_missing", question, text);
        }
        let device = evidence.devices.iter().find(|d| d.name == push.device);
        for line in sent.iter().chain(&results) {
            if device.is_some_and(|device| line.text("device") != device.id) {
                self.fault("record_field", question, "a push line names another device");
            }
            if !names_only(line, &push.question) {
                let text = "a push line names another question";
                self.fault("record_field", question, text);
            }
        }
        // The program may have ended before Apple's answer reached it.
        let cut = same.iter().any(|push| {
            if !push.done {
                return true;
            }
            let span = Span {
                from: push.at,
                to: push.answered_at + MARGIN,
            };
            // Before the last stop the runner waited for the lines of all
            // pushes it knew.
            let settled = evidence.pushes.iter().take(evidence.settled_pushes);
            let known = settled
                .into_iter()
                .any(|settled| std::ptr::eq(settled, *push));
            let lives = evidence.lives.len().saturating_sub(usize::from(known));
            let lives = evidence.lives.iter().take(lives);
            let mut stops = lives.filter_map(|life| life.stop);
            stops.any(|(_, stop)| stop.overlaps(span))
        });
        if results.len() < same.len() && !cut {
            let text = format!(
                "{} push_result lines for {} requests",
                results.len(),
                same.len()
            );
            self.fault("record_missing", question, text);
        }
        for (line, push) in results.iter().zip(&same) {
            let status = line.number("status").unwrap_or_default();
            if push.status != 0 && status != u64::from(push.status) {
                let text = format!("push_result says {status}, Apple said {}", push.status);
                self.fault("record_field", question, text);
            }
            if !push.reason.is_empty() && line.text("reason") != push.reason && push.status != 0 {
                self.fault("record_field", question, "push_result lacks Apple's reason");
            }
        }
    }

    /// One line per receipt, however often the device sent it.
    fn receipts(&mut self) {
        let evidence = self.evidence;
        for (index, receipt) in evidence.receipts.iter().enumerate() {
            let earlier = evidence.receipts[..index].iter().any(|other| {
                other.push == receipt.push
                    && other.event == receipt.event
                    && other.device == receipt.device
                    && other.genuine == receipt.genuine
            });
            if earlier || !receipt.real {
                continue;
            }
            let id = evidence
                .devices
                .iter()
                .find(|device| device.name == receipt.device)
                .map(|device| device.id.as_str())
                .unwrap_or_default();
            // The line's own `event` is "receipt"; the contract does not name
            // the field that holds the receipt's event.
            let lines: Vec<&Line> = self
                .with("receipt", "push", &receipt.push)
                .into_iter()
                .filter(|line| line.text("device") == id && names(&line.fields, &receipt.event))
                .collect();
            let count = lines.len();
            if lines
                .iter()
                .any(|line| !names_only(line, &receipt.question))
            {
                let text = "a receipt line names another question";
                self.fault("record_field", None, text);
            }
            let question = super::facts::episode(evidence, &receipt.question)
                .map(|episode| episode.question.as_str());
            let accepted = evidence.receipts.iter().any(|other| {
                other.push == receipt.push
                    && other.event == receipt.event
                    && other.device == receipt.device
                    && other.genuine
                    && other.acknowledged
            });
            if accepted && count == 0 {
                let text = format!("no receipt line ({}, {})", receipt.device, receipt.event);
                self.fault("record_missing", question, text);
            } else if count > 1 {
                let text = format!("{count} lines for one receipt");
                self.fault("record_twice", question, text);
            } else if !accepted && count > 0 {
                self.fault(
                    "record_invented",
                    question,
                    "a refused receipt was recorded",
                );
            }
        }
    }

    /// A `wait` for a question that nobody ever saw or asked.
    fn invented(&mut self) {
        let excused = ["card_ambiguous", "never_visible", "card_unknown"];
        if self
            .findings
            .iter()
            .any(|finding| excused.contains(&finding.code.as_str()))
        {
            return;
        }
        for line in &self.evidence.record {
            if line.event() == "wait"
                && super::facts::episode(self.evidence, line.text("question")).is_none()
            {
                self.fault("record_invented", None, "a wait line for no known question");
            }
        }
    }

    fn devices(&mut self) {
        let evidence = self.evidence;
        for facts in evidence.devices.iter().filter(|d| !d.id.is_empty()) {
            self.single("device_paired", "device", &facts.id, None);
            if facts.revoked.is_some() {
                self.single("device_revoked", "device", &facts.id, None);
            }
        }
        for line in evidence
            .record
            .iter()
            .filter(|l| l.event() == "device_paired")
        {
            if device(evidence, line.text("device")).is_none() {
                self.fault("record_invented", None, "device_paired for no device");
            }
        }
    }
}

fn names(fields: &Value, word: &str) -> bool {
    fields.as_object().is_some_and(|fields| {
        fields
            .iter()
            .any(|(name, value)| name != "event" && value.as_str() == Some(word))
    })
}

/// Questions whose agent reported a finished tool to a program that knew them
/// and had time to write it down.
pub fn due_resumes(evidence: &Evidence) -> impl Iterator<Item = &Episode> {
    evidence.episodes.iter().filter(|episode| {
        let newer = evidence
            .episodes
            .iter()
            .any(|other| other.question == episode.question && other.life > episode.life);
        let reported = super::facts::ask(evidence, &episode.question).and_then(|ask| ask.tool_ran);
        evidence.expect_resumed
            && !newer
            && reported.is_some_and(|ran| {
                let span = Span {
                    from: ran.from,
                    to: ran.to + MARGIN,
                };
                let lives = &evidence.lives;
                // Before the last stop the runner waited for the line.
                let earlier = lives.len().saturating_sub(1);
                let mut stops = lives.iter().take(earlier).filter_map(|life| life.stop);
                life_at(evidence, ran.from) == episode.life
                    && !stops.any(|(_, stop)| stop.overlaps(span))
            })
    })
}

/// Microseconds between an event and its line in the record, on a busy machine.
const MARGIN: u64 = 200_000;

/// The line names this question or, where the contract does not ask for it,
/// none.
fn names_only(line: &Line, question: &str) -> bool {
    matches!(line.text("question"), named if named.is_empty() || named == question)
}

/// In one epoch by `seq`; a line of an earlier epoch always comes first.
fn comes_before(a: &Line, b: &Line) -> bool {
    a.text("epoch") != b.text("epoch") || a.number("seq") < b.number("seq")
}
