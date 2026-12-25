//! Compares the host record, line by line, with what really happened. A line
//! that is missing, invented or wrong is a fault: the owner's week of real use
//! will be judged by these lines alone.

use std::collections::BTreeMap;

use crate::evidence::{Episode, Evidence, Finding, Line, Micros};
use crate::schedule::Stop;

use super::closing::{closers, first};
use super::facts::{episode, is_due, life_at};

mod answers;
mod pushes;
mod receipts;
mod shape;
mod times;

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
    book.pushes();
    book.answers();
    book.effects();
    book.receipts();
    book.agents();
    book.devices();
    book.known();
    book.times();
}

/// The lines that ought to be there by now and are not.
pub fn missing_lines(evidence: &Evidence) -> Vec<String> {
    let mut findings = Vec::new();
    check(evidence, &mut findings);
    findings
        .into_iter()
        .filter(|finding| finding.code == "record_missing")
        .map(|finding| finding.text)
        .collect()
}

impl<'a> Book<'a> {
    fn fault(&mut self, code: &str, question: Option<&str>, text: impl Into<String>) {
        self.findings.push(Finding::fault(code, question, text));
    }

    fn with(&self, event: &str, name: &str, id: &str) -> Vec<&'a Line> {
        self.evidence
            .record
            .iter()
            .filter(|line| line.event() == event && line.text(name) == id)
            .collect()
    }

    /// At most one line, and one when it is due. Says so when that is not so.
    fn single(
        &mut self,
        event: &str,
        name: &str,
        id: &str,
        question: Option<&str>,
        due: bool,
    ) -> Option<&'a Line> {
        let found = self.with(event, name, id);
        match found.as_slice() {
            [line] => Some(line),
            [] => {
                if due {
                    self.fault("record_missing", question, format!("no {event} line"));
                }
                None
            }
            [line, ..] => {
                let text = format!("{} {event} lines instead of one", found.len());
                self.fault("record_twice", question, text);
                Some(line)
            }
        }
    }

    /// Each start of the program with its `start` and `stop`.
    fn lives(&mut self) {
        let evidence = self.evidence;
        let mut epochs: Vec<&str> = Vec::new();
        for line in &evidence.record {
            // Files need not come in the order of time, but `seq` does.
            if !epochs.contains(&line.text("epoch")) {
                epochs.push(line.text("epoch"));
            }
        }
        let first = |epoch: &str| {
            let lines = evidence.record.iter();
            let own = lines.filter(|line| line.text("epoch") == epoch);
            own.filter_map(|line| line.number("seq")).min()
        };
        epochs.sort_by_key(|epoch| first(epoch));
        if epochs.len() != evidence.lives.len() {
            let text = format!(
                "{} epochs for {} starts of the program",
                epochs.len(),
                evidence.lives.len()
            );
            self.fault("record_epoch", None, text);
            return;
        }
        self.epochs.clone_from(&epochs);
        for (epoch, life) in epochs.iter().zip(&evidence.lives) {
            let of = |event: &str| -> Vec<&Line> {
                let mut lines = self.with(event, "epoch", epoch);
                lines.retain(|line| line.event() == event);
                lines
            };
            let (starts, stops) = (of("start"), of("stop"));
            match starts.as_slice() {
                [] => self.fault("record_missing", None, "no start line for an epoch"),
                [start] => {
                    if start.text("host") != evidence.hub {
                        self.fault("record_field", None, "start names another host");
                    }
                    if !start.text("version").ends_with("+trial") {
                        let text = "start does not say that this is a trial";
                        self.fault("record_field", None, text);
                    }
                }
                _ => self.fault("record_twice", None, "two start lines in an epoch"),
            }
            let is_clean = matches!(life.stop, Some((Stop::Terminate, _)));
            if is_clean && stops.is_empty() {
                self.fault("record_missing", None, "no stop line for a clean end");
            } else if stops.len() > 1 {
                self.fault("record_twice", None, "two stop lines in an epoch");
            } else if matches!(life.stop, Some((Stop::Kill, _))) && !stops.is_empty() {
                self.fault("record_invented", None, "a stop line for a killed program");
            }
        }
    }

    fn question(&mut self, episode: &'a Episode) {
        let evidence = self.evidence;
        let question = Some(episode.question.as_str());
        // A question can be seen only after its line is on disk.
        let wait = self.single("wait", "question", &episode.id, question, true);
        if let Some(wait) = wait {
            let card = &episode.card;
            let expected = [
                ("host", evidence.hub.as_str()),
                ("source", "claude_hook"),
                ("kind", card.kind.as_str()),
            ];
            for (name, value) in expected {
                if wait.text(name) != value {
                    let text = format!("wait: {name} is not {value:?}");
                    self.fault("record_field", question, text);
                }
            }
            if wait.fields["answerable"] != true
                || wait.number("expires_ms") != Some(card.expires_ms)
            {
                let text = "wait: answerable or expires_ms is not the card's";
                self.fault("record_field", question, text);
            }
            let sent = self.with("push_sent", "question", &episode.id);
            if sent.iter().any(|sent| !comes_before(wait, sent)) {
                self.fault("record_order", question, "a push was sent before wait");
            }
        }
        let closers = closers(evidence, episode);
        let due = self.has_ended(episode, closers.first().map(|closer| closer.span.to));
        let resolved = self.single("resolved", "question", &episode.id, question, due);
        if let Some(resolved) = resolved {
            let allowed: Vec<(&str, &str)> = first(&closers)
                .iter()
                .flat_map(|closer| closer.ends())
                .copied()
                .collect();
            let ends = (resolved.text("by"), resolved.text("reason"));
            if !allowed.contains(&ends) {
                let text = format!("resolved says {ends:?}, expected one of {allowed:?}");
                self.fault("record_field", question, text);
            }
        }
        self.resumed(episode);
    }

    /// Its end must be written down by now: something ended it while the
    /// program had time to notice, or the program has started again since.
    fn has_ended(&self, episode: &Episode, closed: Option<Micros>) -> bool {
        let life = self.evidence.lives.get(episode.life);
        let stopped = life.and_then(|life| life.stop);
        closed.is_some_and(|at| is_due(self.evidence, at))
            || matches!(stopped, Some((Stop::Terminate, _)))
            || self.has_started_again(episode)
    }

    /// A later start of the program was ready to work.
    fn has_started_again(&self, episode: &Episode) -> bool {
        let next = self.evidence.lives.get(episode.life + 1);
        next.is_some_and(|next| next.start.to > next.start.from)
    }

    /// The agent reported the tool that a device had allowed.
    fn resumed(&mut self, episode: &'a Episode) {
        let evidence = self.evidence;
        let ask = super::facts::ask(evidence, &episode.question);
        let newer = evidence
            .episodes
            .iter()
            .any(|other| other.question == episode.question && other.life > episode.life);
        let ran = ask
            .filter(|ask| super::agents::is_heard(ask) && !newer)
            .and_then(|ask| ask.tool_ran);
        // A program that has started again need not know the agent any more.
        let due = evidence.expect_resumed
            && ran.is_some_and(|ran| {
                is_due(evidence, ran.to) && life_at(evidence, ran.to) == episode.life
            });
        let question = Some(episode.question.as_str());
        let line = self.single("resumed", "question", &episode.id, question, due);
        let never_ran = ask.is_some_and(|ask| ask.won.is_none());
        if line.is_some() && never_ran {
            let text = "resumed, but the agent still waited";
            self.fault("record_invented", question, text);
        }
    }

    /// One agent keeps its identifier, and no two share one.
    fn agents(&mut self) {
        let evidence = self.evidence;
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        for line in evidence.record.iter().filter(|line| line.event() == "wait") {
            let ask = episode(evidence, line.text("question"))
                .and_then(|episode| super::facts::ask(evidence, &episode.question));
            let Some(ask) = ask else {
                continue;
            };
            let id = line.text("agent");
            let shared = names
                .iter()
                .any(|(name, other)| *name != ask.agent && *other == id);
            let first = names.entry(&ask.agent).or_insert(id);
            if shared || *first != id {
                let text = "wait: two agents share an identifier, or one has two";
                self.fault("record_field", Some(&ask.question), text);
            }
        }
    }

    fn devices(&mut self) {
        let evidence = self.evidence;
        for facts in evidence.devices.iter().filter(|d| !d.id.is_empty()) {
            let paired = self.single("device_paired", "device", &facts.id, None, true);
            if paired.is_some_and(|line| line.text("kind") != facts.kind.word()) {
                self.fault("record_field", None, "device_paired names another kind");
            }
            if facts.revoked.is_some() {
                self.single("device_revoked", "device", &facts.id, None, true);
            } else if !self.with("device_revoked", "device", &facts.id).is_empty() {
                self.fault(
                    "record_invented",
                    None,
                    "device_revoked for a paired device",
                );
            }
        }
    }

    /// No line may speak of something nobody else has ever heard of.
    fn known(&mut self) {
        let evidence = self.evidence;
        // The runner itself did not see everything then.
        let excused = ["card_ambiguous", "never_visible", "card_unknown"];
        let is_blind = self
            .findings
            .iter()
            .any(|finding| excused.contains(&finding.code.as_str()));
        for line in &evidence.record {
            let event = line.event();
            // Of an answer the envelope may name anything.
            let is_press = matches!(event, "answer_received" | "answer_decided");
            let id = line.text("question");
            if !id.is_empty() && !is_press && !is_blind && episode(evidence, id).is_none() {
                self.fault(
                    "record_invented",
                    None,
                    format!("a {event} line for no known question"),
                );
            }
            let device = line.text("device");
            if !device.is_empty() && super::facts::device(evidence, device).is_none() {
                self.fault(
                    "record_invented",
                    None,
                    format!("a {event} line for no known device"),
                );
            }
            if matches!(event, "link_up" | "link_down") {
                self.fault(
                    "record_invented",
                    None,
                    "a link, but there is one host only",
                );
            }
            if event == "gap" {
                let text = format!(
                    "the program may have missed something: {}",
                    line.text("source")
                );
                self.findings.push(Finding::note("record_gap", None, text));
            }
        }
        self.unsigned();
    }

    /// Envelopes without a line of their own: at most one line an hour with
    /// their number, and one before a clean end. No trial lasts an hour.
    fn unsigned(&mut self) {
        let evidence = self.evidence;
        let is_refused = |attempt: &&crate::evidence::Attempt| {
            matches!(super::facts::result(attempt), "unauthorized" | "malformed")
        };
        for (at, life) in evidence.lives.iter().enumerate() {
            let own =
                |attempt: &&crate::evidence::Attempt| life_at(evidence, attempt.span.from) == at;
            let all = evidence.attempts.iter().filter(own);
            // What was no envelope at all, or got no reply, may count or not.
            let least = all
                .clone()
                .filter(|attempt| is_refused(attempt) && attempt.broken.is_none())
                .count();
            let most = all
                .filter(|a| is_refused(a) || super::facts::result(a).is_empty())
                .count();
            let counts: Vec<u64> = evidence
                .record
                .iter()
                .filter(|line| line.event() == "refused_unsigned")
                .filter(|line| {
                    self.epochs
                        .get(at)
                        .is_some_and(|e| line.text("epoch") == *e)
                })
                .filter_map(|line| line.number("count"))
                .collect();
            let count = counts.iter().sum::<u64>();
            let is_clean = matches!(life.stop, Some((Stop::Terminate, _)));
            if is_clean && count < u64::try_from(least).unwrap_or(u64::MAX) {
                let text = format!("refused_unsigned counts {count} of {least} envelopes");
                self.fault("record_missing", None, text);
            }
            if counts.len() > 1 || count > u64::try_from(most).unwrap_or(u64::MAX) {
                let text = "refused_unsigned: a second line, or a count too high";
                self.fault("record_invented", None, text);
            }
        }
    }
}

/// `seq` counts over all starts of the program.
fn comes_before(a: &Line, b: &Line) -> bool {
    a.number("seq") < b.number("seq")
}
