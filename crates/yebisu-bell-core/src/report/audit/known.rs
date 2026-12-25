//! What all records together say about questions, presses and devices, read
//! once before the walk.

use super::{Options, Record, Role, in_range};
use crate::{
    desk::Outcome,
    id::{DeviceId, HostId, QuestionId, RequestId},
    record::Event,
    report::clock::{At, Clocks},
};
use std::collections::{HashMap, HashSet};

/// One press of a person: the device and the number it drew.
pub(super) type Press = (DeviceId, RequestId);

/// The hub gives up on an answer that is on its way to another host after two
/// minutes. A record of that host that ends sooner may only lack its lines.
const ON_THE_WAY_MS: i64 = 120_000;

pub(super) struct Known {
    /// The questions each press was received for.
    received: HashMap<Press, HashSet<QuestionId>>,
    committed: HashSet<(QuestionId, RequestId)>,
    /// The record that has the wait line of each question's own host.
    home: HashMap<QuestionId, usize>,
    /// Questions of hosts whose record is not here.
    foreign: HashSet<QuestionId>,
    /// The first line of each record that names a press; for the hub, the line
    /// that says it was received there.
    named: HashMap<(Press, usize), At>,
    /// What the hub says was decided about a press.
    told: HashMap<Press, Outcome>,
    /// The records that say how a press was decided.
    decided: HashSet<(Press, usize)>,
    /// When each device was removed, and when it was paired again.
    removed: HashMap<DeviceId, Vec<(At, Option<At>)>>,
    ends: Vec<Option<At>>,
    clocks: Clocks,
    hub: Option<usize>,
    /// No line of any record is known to be missing.
    pub whole: bool,
}

impl Known {
    pub fn new(records: &[Record]) -> Self {
        let hub = records.iter().position(|record| record.role == Role::Hub);
        let mut known = Self {
            received: HashMap::new(),
            committed: HashSet::new(),
            home: HashMap::new(),
            foreign: HashSet::new(),
            named: HashMap::new(),
            told: HashMap::new(),
            decided: HashSet::new(),
            removed: HashMap::new(),
            ends: Vec::new(),
            clocks: Clocks::new(hub),
            hub,
            whole: records.iter().all(Record::whole),
        };
        let hosts: Vec<Option<HostId>> = records.iter().map(Record::host).collect();
        let mut asked: HashMap<QuestionId, At> = HashMap::new();
        let mut heard: HashMap<QuestionId, At> = HashMap::new();
        for (record, lines) in records.iter().enumerate() {
            let mut last = None;
            for (position, line) in lines.lines.iter().enumerate() {
                let at = At::new(record, position, line);
                last = Some(at);
                if let Event::Wait { question, host, .. } = &line.event {
                    if hosts[record].is_none_or(|own| own == *host) {
                        known.home.insert(*question, record);
                        asked.entry(*question).or_insert(at);
                    } else if !hosts.contains(&Some(*host)) {
                        known.foreign.insert(*question);
                    }
                }
                if hub == Some(record)
                    && let Event::PushSent {
                        question: Some(question),
                        ..
                    }
                    | Event::AnswerReceived { question, .. } = &line.event
                {
                    heard.entry(*question).or_insert(at);
                }
                known.collect(at, &line.event);
            }
            known.ends.push(last);
        }
        // The hub names a question after it was asked, and passes an answer on
        // after it has received it.
        for (question, at) in &asked {
            if let Some(heard) = heard.get(question) {
                known.clocks.learn(at, heard);
            }
        }
        for ((press, record), at) in &known.named {
            let first = hub.and_then(|hub| known.named.get(&(*press, hub)));
            if let Some(first) = first.filter(|_| hub != Some(*record)) {
                known.clocks.learn(first, at);
            }
        }
        known
    }

    fn collect(&mut self, at: At, event: &Event) {
        match event {
            Event::AnswerReceived {
                question,
                device,
                request,
                ..
            } => {
                let press = (*device, *request);
                self.named.entry((press, at.record)).or_insert(at);
                self.received.entry(press).or_default().insert(*question);
            }
            Event::AnswerDecided {
                device,
                request,
                outcome,
                ..
            } => {
                let press = (*device, *request);
                self.decided.insert((press, at.record));
                if self.hub == Some(at.record) {
                    self.told.insert(press, *outcome);
                } else {
                    self.named.entry((press, at.record)).or_insert(at);
                }
            }
            Event::Committed {
                question,
                device,
                request,
                ..
            } => {
                if self.hub != Some(at.record) {
                    let press = (*device, *request);
                    self.named.entry((press, at.record)).or_insert(at);
                }
                self.committed.insert((*question, *request));
            }
            Event::DeviceRevoked { device } => {
                let removed = self.removed.entry(*device).or_default();
                if removed.last().is_none_or(|(_, again)| again.is_some()) {
                    removed.push((at, None));
                }
            }
            Event::DevicePaired { device, .. } => {
                let removed = self.removed.get_mut(device);
                if let Some((_, again @ None)) = removed.and_then(|removed| removed.last_mut()) {
                    *again = Some(at);
                }
            }
            _ => {}
        }
    }

    pub fn received(&self, press: &Press) -> Option<&HashSet<QuestionId>> {
        self.received.get(press)
    }

    /// Whether the line at `at` tells a device `applied` although no record has
    /// the acceptance: `Some(true)` if that is certain.
    pub fn applied_unseen(
        &self,
        at: &At,
        question: QuestionId,
        request: RequestId,
    ) -> Option<bool> {
        if self.committed.contains(&(question, request)) || self.foreign.contains(&question) {
            return None;
        }
        let complete = |home: &usize| *home == at.record || self.reaches(*home, at);
        Some(self.whole && self.home.get(&question).is_some_and(complete))
    }

    /// Whether the answer accepted at `at` came from a device that had been
    /// removed: `Some(true)` if that is certain, `Some(false)` if the clocks of
    /// two hosts cannot tell.
    pub fn removed(&self, press: &Press, at: &At) -> Option<bool> {
        let passed_on = self.hub.and_then(|hub| self.named.get(&(*press, hub)));
        let within = |from: &At, to: &Option<At>, line: &At| {
            from.record == line.record
                && from.position < line.position
                && to.is_none_or(|to| line.position < to.position)
        };
        let removed = self.removed.get(&press.0)?.iter();
        removed
            .filter_map(|(from, to)| {
                if from.record == at.record {
                    return within(from, to, at).then_some(true);
                }
                // The order of the hub's lines needs no clock.
                if passed_on.is_some_and(|passed_on| within(from, to, passed_on)) {
                    return Some(true);
                }
                let since = self.clocks.between(from, at);
                let until = to.map(|to| self.clocks.between(at, &to));
                let perhaps = since.high_ms > 0 && until.is_none_or(|until| until.high_ms > 0);
                let certain = since.low_ms > 0 && until.is_none_or(|until| until.low_ms > 0);
                perhaps.then_some(certain)
            })
            .max()
    }

    /// Whether the records of the other hosts are as new as the hub's, as far as
    /// an answer in the range can depend on it: every question the hub pushed is
    /// in one, and so is what became of every answer it passed on.
    pub fn current(&self, records: &[Record], options: &Options) -> bool {
        let Some(hub) = self.hub else {
            return false;
        };
        let mut lines = records[hub].lines.iter().enumerate();
        lines.all(|(position, line)| match &line.event {
            _ if !in_range(options, line.at_ms) => true,
            Event::PushSent {
                question: Some(question),
                ..
            } => self.home.contains_key(question) || self.foreign.contains(question),
            Event::AnswerReceived {
                question,
                device,
                request,
                ..
            } => {
                let at = At::new(hub, position, line);
                self.followed(hub, &at, *question, &(*device, *request))
            }
            _ => true,
        })
    }

    /// Whether it is known what became of an answer the hub received at `at`.
    fn followed(&self, hub: usize, at: &At, question: QuestionId, press: &Press) -> bool {
        let refused = self.told.get(press).is_some_and(|outcome| {
            !matches!(
                outcome,
                Outcome::Applied | Outcome::Started | Outcome::Lost | Outcome::Unknown
            )
        });
        refused
            || match self.home.get(&question) {
                // The hub's own agents have their lines in this same record.
                Some(home) if *home == hub => true,
                Some(home) => self.decided.contains(&(*press, *home)) || self.reaches(*home, at),
                None => self.foreign.contains(&question),
            }
    }

    /// Whether `record` goes on for so long after `at` that it would have what
    /// followed from it.
    fn reaches(&self, record: usize, at: &At) -> bool {
        let end = self.ends.get(record).and_then(Option::as_ref);
        end.is_some_and(|end| self.clocks.between(at, end).low_ms > ON_THE_WAY_MS)
    }
}
