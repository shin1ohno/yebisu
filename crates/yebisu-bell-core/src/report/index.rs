//! Joins the lines of all records by question, push and device. Nothing is
//! judged here.

use super::{
    clock::{At, Claim, Clocks, bounded},
    device::{Device, devices},
    input::{Record, Role},
    line::question_of,
};
use crate::{
    desk::{Closed, Outcome},
    id::{DeviceId, HostId, PushId, QuestionId, RequestId},
    record::{EndedBy, Event, Handed, Proof, PushPurpose, PushStatus, Seen},
};
use std::collections::{BTreeMap, HashMap};

/// The line that opened a question.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wait<'a> {
    pub at: At,
    /// How long before the line the devices could have been told: since the
    /// source had seen it, or later when somebody was at the terminal. Every
    /// time of the report counts from there.
    pub lead_ms: i64,
    /// Written by the hub about another host: that host's record is not here.
    pub copy: bool,
    pub host: HostId,
    pub agent: &'a str,
    pub source: &'a str,
    pub kind: &'a str,
    pub answerable: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Push<'a> {
    pub purpose: PushPurpose,
    pub question: Option<QuestionId>,
    pub device: DeviceId,
    /// One for each attempt that was made.
    pub sent: Vec<At>,
    pub results: Vec<(At, PushStatus, Option<&'a str>)>,
    /// Why no attempt was made, such as `no_token`.
    pub kept: Option<(PushStatus, Option<&'a str>)>,
}

/// The attempt number of a push that never left the hub. The first one that
/// does is number 1.
pub(super) const NOT_SENT: u8 = 0;

#[derive(Clone, Copy, Debug)]
pub(super) struct Note {
    pub at: At,
    pub push: PushId,
    /// `None` when the line of the push is missing.
    pub purpose: Option<PushPurpose>,
    pub device: DeviceId,
    pub seen: Seen,
    pub claim: Claim,
    pub opened: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Press<'a> {
    pub at: At,
    pub device: DeviceId,
    pub request: RequestId,
    pub surface: &'a str,
    pub sent_ms: u64,
}

/// Everything the records say about one question, in the order of each record.
#[derive(Clone, Debug, Default)]
pub(super) struct Question<'a> {
    pub wait: Option<Wait<'a>>,
    /// Pushes that asked, in the order they were first sent.
    pub asks: Vec<PushId>,
    pub notes: Vec<Note>,
    pub received: Vec<Press<'a>>,
    pub decided: Vec<(At, DeviceId, RequestId, Outcome)>,
    pub committed: Vec<(At, DeviceId, RequestId)>,
    pub handed: Vec<(At, RequestId, Handed)>,
    pub proved: Vec<(At, RequestId, Proof)>,
    pub resolved: Vec<(At, EndedBy, Closed)>,
    /// With how long before the line the agent was seen working.
    pub resumed: Vec<(At, i64)>,
    /// The first line of the hub that names this question.
    pub at_hub: Option<At>,
}

pub(super) struct Index<'a> {
    pub records: &'a [Record],
    pub hub: Option<usize>,
    pub hosts: Vec<Option<HostId>>,
    pub questions: BTreeMap<QuestionId, Question<'a>>,
    pub pushes: HashMap<PushId, Push<'a>>,
    pub devices: BTreeMap<DeviceId, Device>,
    pub clocks: Clocks,
    /// Receipts that contradict the push they name.
    pub stray: u64,
}

impl<'a> Index<'a> {
    pub fn new(records: &'a [Record]) -> Self {
        let hub = records.iter().position(|record| record.role == Role::Hub);
        let mut index = Self {
            records,
            hub,
            hosts: records.iter().map(Record::host).collect(),
            questions: BTreeMap::new(),
            pushes: HashMap::new(),
            devices: BTreeMap::new(),
            clocks: Clocks::new(hub),
            stray: 0,
        };
        index.collect_pushes();
        for (record, lines) in records.iter().enumerate() {
            for (position, line) in lines.lines.iter().enumerate() {
                index.collect(At::new(record, position, line), &line.event);
            }
        }
        if let Some(hub) = hub {
            index.devices = devices(&records[hub], hub, &index.pushes);
        }
        index.compare_clocks();
        index
    }

    /// First, because a receipt may name a push of an earlier or a later file.
    fn collect_pushes(&mut self) {
        for (record, lines) in self.records.iter().enumerate() {
            for (position, line) in lines.lines.iter().enumerate() {
                let at = At::new(record, position, line);
                if let Event::PushSent {
                    push,
                    purpose,
                    question,
                    device,
                    attempt,
                } = &line.event
                {
                    let sent = (*attempt != NOT_SENT).then_some(at);
                    if let Some(held) = self.pushes.get_mut(push) {
                        held.sent.extend(sent);
                        continue;
                    }
                    let first = Push {
                        purpose: *purpose,
                        question: *question,
                        device: *device,
                        sent: sent.into_iter().collect(),
                        results: Vec::new(),
                        kept: None,
                    };
                    self.pushes.insert(*push, first);
                    if let (PushPurpose::Ask, Some(question)) = (purpose, question) {
                        self.question(*question).asks.push(*push);
                    }
                }
            }
        }
    }

    fn collect(&mut self, at: At, event: &'a Event) {
        if self.hub == Some(at.record)
            && let Some(question) = question_of(event)
        {
            self.question(question).at_hub.get_or_insert(at);
        }
        match event {
            Event::Wait {
                question,
                host,
                agent,
                source,
                kind,
                answerable,
                seen_ms,
                expires_ms: _,
                held_ms,
            } => {
                let home = self.hosts.get(at.record).copied().flatten();
                let copy = home.is_some_and(|home| home != *host);
                let wait = Wait {
                    at,
                    lead_ms: lead(at.wall, *seen_ms) - bounded(*held_ms),
                    copy,
                    host: *host,
                    agent,
                    source,
                    kind,
                    answerable: *answerable,
                };
                let held = &mut self.question(*question).wait;
                // The host where the agent runs knows best when it began.
                if held.is_none_or(|held| held.copy && !copy) {
                    *held = Some(wait);
                }
            }
            Event::PushResult {
                push,
                status,
                reason,
                attempt,
                ..
            } => {
                if let Some(push) = self.pushes.get_mut(push) {
                    if *attempt == NOT_SENT {
                        push.kept = Some((*status, reason.as_deref()));
                    } else {
                        push.results.push((at, *status, reason.as_deref()));
                    }
                }
            }
            Event::AnswerReceived {
                question,
                device,
                request,
                surface,
                sent_ms,
                ..
            } => self.question(*question).received.push(Press {
                at,
                device: *device,
                request: *request,
                surface,
                sent_ms: *sent_ms,
            }),
            Event::AnswerDecided {
                question,
                device,
                request,
                outcome,
                ..
            } => {
                let entry = (at, *device, *request, *outcome);
                self.question(*question).decided.push(entry);
            }
            Event::Committed {
                question,
                device,
                request,
                ..
            } => {
                let entry = (at, *device, *request);
                self.question(*question).committed.push(entry);
            }
            Event::HandedOver {
                question,
                request,
                result,
            } => {
                let entry = (at, *request, *result);
                self.question(*question).handed.push(entry);
            }
            Event::Resolved {
                question,
                by,
                reason,
            } => self.question(*question).resolved.push((at, *by, *reason)),
            Event::Proved {
                question,
                request,
                result,
            } => {
                let entry = (at, *request, *result);
                self.question(*question).proved.push(entry);
            }
            Event::Resumed { question, seen_ms } => {
                let entry = (at, lead(at.wall, *seen_ms));
                self.question(*question).resumed.push(entry);
            }
            Event::Receipt { .. } => self.collect_receipt(at, event),
            _ => {}
        }
    }

    fn collect_receipt(&mut self, at: At, event: &Event) {
        let Event::Receipt {
            push,
            question,
            device,
            seen,
            device_ms,
            offset_ms,
            error_ms,
            opened,
            surface: _,
        } = event
        else {
            return;
        };
        let sent = self.pushes.get(push);
        let named = sent.and_then(|sent| sent.question);
        let foreign = sent.is_some_and(|sent| sent.device != *device)
            || matches!((named, question), (Some(named), Some(said)) if named != *said);
        if foreign {
            self.stray = self.stray.saturating_add(1);
            return;
        }
        let note = Note {
            at,
            push: *push,
            purpose: sent.map(|sent| sent.purpose),
            device: *device,
            seen: *seen,
            claim: Claim::new(*device_ms, *offset_ms, *error_ms),
            opened: *opened,
        };
        if let Some(question) = named.or(*question) {
            self.question(question).notes.push(note);
        }
    }

    fn question(&mut self, question: QuestionId) -> &mut Question<'a> {
        self.questions.entry(question).or_default()
    }

    /// The order of cause and effect across two hosts bounds their clocks: the
    /// hub cannot name a question before it was asked, and a host cannot
    /// receive an answer before the hub had it.
    fn compare_clocks(&mut self) {
        let hub = self.hub;
        for question in self.questions.values() {
            if let (Some(wait), Some(at_hub)) = (&question.wait, &question.at_hub) {
                self.clocks.learn(&wait.at, at_hub);
            }
            let mut at_hub: HashMap<(DeviceId, RequestId), &At> = HashMap::new();
            for press in &question.received {
                if hub == Some(press.at.record) {
                    at_hub
                        .entry((press.device, press.request))
                        .or_insert(&press.at);
                }
            }
            for press in &question.received {
                if let Some(first) = at_hub.get(&(press.device, press.request)) {
                    self.clocks.learn(first, &press.at);
                }
            }
        }
    }

    /// Questions that were certainly asked although no line says when their
    /// wait began. They cannot be rows, so they are counted. A refused answer
    /// proves nothing: a device can name any question.
    pub fn without_wait(&self) -> u64 {
        let asked = self.questions.values().filter(|question| {
            let named = !question.asks.is_empty()
                || !question.notes.is_empty()
                || !question.committed.is_empty()
                || !question.handed.is_empty()
                || !question.resolved.is_empty()
                || !question.resumed.is_empty();
            question.wait.is_none() && named
        });
        u64::try_from(asked.count()).unwrap_or(u64::MAX)
    }
}

/// How long before `wall` the source saw what the line says. `seen` is on the
/// same wall clock; a value after the line, or more than a day before it, cannot
/// be and is not used.
fn lead(wall: i64, seen_ms: u64) -> i64 {
    let lead = wall - bounded(seen_ms);
    if (0..=86_400_000).contains(&lead) {
        lead
    } else {
        0
    }
}
