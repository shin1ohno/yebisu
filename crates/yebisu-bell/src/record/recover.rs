//! What earlier runs left behind. Questions never survive a restart, so every
//! wait of this host that is still open in the record ends with the start of the
//! next run. A hub's record also has copies of its satellites' waits; those are
//! not its own to end.

use crate::hub::{REMEMBERED_RECEIPTS, ReceiptKey};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::Duration,
};
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    id::{DeviceId, Digest, HostId, QuestionId, RequestId},
    record::{EndedBy, Event, Handed, Line},
};

/// Decisions given back to the desk; it does not remember more.
const MAX_DECIDED: usize = 4_096;
/// Lines of this host that its hub may still lack.
pub(super) const MAX_LINES: usize = 4_096;
/// Questions of other hosts whose copies are remembered.
pub(crate) const MAX_COPIED: usize = 65_536;

/// A press that was decided before, so its retry gets the same result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decided {
    pub device: DeviceId,
    pub request: RequestId,
    /// SHA-256 of the signed bytes.
    pub content: [u8; 32],
    pub outcome: Outcome,
}

/// Which lines about a question of another host this record already has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Copied {
    pub question: QuestionId,
    pub host: HostId,
    pub resolved: bool,
    pub resumed: bool,
    pub proved: bool,
}

/// The last line about one device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Paired,
    Revoked,
}

#[derive(Clone, Debug, Default)]
pub struct Recovered {
    /// When the last run wrote its last line, and whether it ended with that.
    last: Option<(u64, bool)>,
    /// Oldest first.
    pub decided: Vec<Decided>,
    /// Presses that were received and not decided, oldest first. A hub may have
    /// passed them on to a satellite.
    pub undecided: Vec<(DeviceId, RequestId)>,
    /// The lines that end every wait of earlier runs, to be written before the
    /// first question of this run.
    pub closing: Vec<Event>,
    /// The newest receipts, oldest first. Devices repeat those whose
    /// acknowledgement got lost.
    pub receipts: Vec<ReceiptKey>,
    /// What a hub has copied from its satellites, oldest first.
    pub copied: Vec<Copied>,
    /// The newest lines about this host's own questions, oldest first. A
    /// satellite brings its hub those that are missing there.
    pub lines: Vec<Line>,
    /// The devices of these weeks. An identifier is used once, so one that was
    /// revoked never comes back.
    pub devices: HashMap<DeviceId, Standing>,
}

#[derive(Default)]
struct Unfinished {
    host: Option<HostId>,
    committed: Option<(DeviceId, RequestId, String)>,
    handed: Option<Handed>,
    decided: bool,
}

/// Follows the lines of earlier runs, oldest first.
#[derive(Default)]
pub(super) struct Recovery {
    /// The host whose record this is, from the last `start` line.
    home: Option<HostId>,
    open: BTreeMap<QuestionId, Unfinished>,
    decided: VecDeque<Decided>,
    undecided: VecDeque<(DeviceId, RequestId)>,
    receipts: VecDeque<ReceiptKey>,
    asked: Asked,
    lines: VecDeque<Line>,
    devices: HashMap<DeviceId, Standing>,
    last: Option<(u64, bool)>,
}

/// Questions and their hosts, oldest first.
#[derive(Default)]
struct Asked {
    by: HashMap<QuestionId, Copied>,
    order: VecDeque<QuestionId>,
}

impl Asked {
    fn add(&mut self, question: QuestionId, host: HostId) {
        let copied = Copied {
            question,
            host,
            resolved: false,
            resumed: false,
            proved: false,
        };
        if self.by.insert(question, copied).is_none() {
            self.order.push_back(question);
        }
        while self.order.len() > MAX_COPIED {
            if let Some(oldest) = self.order.pop_front() {
                self.by.remove(&oldest);
            }
        }
    }
}

impl Recovery {
    /// Whether the record has said whose it is.
    pub(super) fn knows_home(&self) -> bool {
        self.home.is_some()
    }

    pub(super) fn home(&mut self, host: HostId) {
        self.home = Some(host);
    }

    pub(super) fn take(&mut self, line: &Line) {
        self.last = Some((line.at_ms, matches!(line.event, Event::Stop {})));
        if is_copied(&line.event) {
            self.lines.push_back(line.clone());
            if self.lines.len() > MAX_LINES {
                self.lines.pop_front();
            }
        }
        match &line.event {
            Event::Start { host, .. } => self.home(*host),
            Event::DevicePaired { device, .. } => {
                // It can come after that of a removal at the same moment.
                self.devices.entry(*device).or_insert(Standing::Paired);
            }
            Event::DeviceRevoked { device } => {
                self.devices.insert(*device, Standing::Revoked);
            }
            Event::Wait { question, host, .. } => {
                let open = Unfinished {
                    host: Some(*host),
                    ..Unfinished::default()
                };
                self.open.insert(*question, open);
                self.asked.add(*question, *host);
            }
            Event::Resumed { question, .. } => {
                if let Some(asked) = self.asked.by.get_mut(question) {
                    asked.resumed = true;
                }
            }
            Event::Proved { question, .. } => {
                if let Some(asked) = self.asked.by.get_mut(question) {
                    asked.proved = true;
                }
            }
            Event::Committed {
                question,
                device,
                request,
                content,
            } => {
                // It is written again at the end of this wait. Whatever else a
                // damaged line holds here must not make that line too long.
                let content = Digest::parse(content)
                    .map(|content| content.to_string())
                    .unwrap_or_default();
                self.open.entry(*question).or_default().committed =
                    Some((*device, *request, content));
            }
            Event::HandedOver {
                question, result, ..
            } => {
                if let Some(wait) = self.open.get_mut(question) {
                    wait.handed = Some(*result);
                }
            }
            Event::AnswerReceived {
                device, request, ..
            } => {
                self.undecided.push_back((*device, *request));
                if self.undecided.len() > MAX_DECIDED {
                    self.undecided.pop_front();
                }
            }
            Event::AnswerDecided {
                question,
                device,
                request,
                content,
                outcome,
            } => {
                self.undecided
                    .retain(|(by, press)| (by, press) != (device, request));
                self.remember(*device, *request, content, *outcome);
                if let Some(wait) = self.open.get_mut(question)
                    && let Some((by, press, _)) = &wait.committed
                {
                    wait.decided |= (by, press) == (device, request);
                }
            }
            Event::Resolved { question, .. } => {
                self.open.remove(question);
                if let Some(asked) = self.asked.by.get_mut(question) {
                    asked.resolved = true;
                }
            }
            Event::Receipt {
                push, device, seen, ..
            } => {
                self.receipts.push_back((*device, *push, *seen));
                if self.receipts.len() > REMEMBERED_RECEIPTS {
                    self.receipts.pop_front();
                }
            }
            _ => {}
        }
    }

    fn remember(&mut self, device: DeviceId, request: RequestId, content: &str, outcome: Outcome) {
        // A damaged hash only costs this press its memory; it cannot be applied
        // again, because its question belongs to an earlier run.
        let Ok(content) = Digest::parse(content) else {
            return;
        };
        self.decided.push_back(Decided {
            device,
            request,
            content: *content.as_bytes(),
            outcome,
        });
        while self.decided.len() > MAX_DECIDED {
            self.decided.pop_front();
        }
    }

    pub(super) fn finish(mut self) -> Recovered {
        let mut closing = Vec::new();
        let home = self.home;
        let foreign = |host: Option<HostId>| host.is_some() && home.is_some() && host != home;
        for (question, wait) in std::mem::take(&mut self.open) {
            if foreign(wait.host) {
                continue;
            }
            let mut result = None;
            if let Some((device, request, content)) = wait.committed {
                // The run ended between the commit and the result. The agent
                // may have the answer, and only `unknown` says so.
                let handed = wait.handed.unwrap_or(Handed::Unknown);
                if wait.handed.is_none() {
                    closing.push(Event::HandedOver {
                        question,
                        request,
                        result: handed,
                    });
                }
                if !wait.decided {
                    let outcome = outcome(handed);
                    self.remember(device, request, &content, outcome);
                    closing.push(Event::AnswerDecided {
                        question,
                        device,
                        request,
                        content,
                        outcome,
                    });
                }
                result = Some(handed);
            }
            let (by, reason) = match result {
                Some(Handed::Applied | Handed::Started) => (EndedBy::Device, Closed::Answered),
                Some(Handed::Lost) => (EndedBy::Terminal, Closed::AnsweredAtTerminal),
                Some(Handed::Unknown) | None => (EndedBy::AgentGone, Closed::Withdrawn),
            };
            closing.push(Event::Resolved {
                question,
                by,
                reason,
            });
        }
        let asked = &self.asked;
        let copied: Vec<Copied> = asked
            .order
            .iter()
            .filter_map(|question| asked.by.get(question))
            .filter(|copied| foreign(Some(copied.host)))
            .copied()
            .collect();
        // Those that a hub copied are not this host's to report again.
        let own = |line: &Line| {
            let question = question_of(&line.event);
            let asked = question.and_then(|question| asked.by.get(&question));
            asked.is_none_or(|asked| !foreign(Some(asked.host)))
        };
        let lines = std::mem::take(&mut self.lines);
        let lines = lines.into_iter().filter(own).collect();
        Recovered {
            last: self.last,
            decided: self.decided.into(),
            undecided: self.undecided.into(),
            closing,
            receipts: self.receipts.into(),
            copied,
            lines,
            devices: self.devices,
        }
    }
}

impl Recovered {
    /// How long ago the last run ended, at least. One that was killed may have been
    /// silent for days before, so its last line says nothing. `None` without one.
    pub(crate) fn since_last(&self, now_ms: u64) -> Option<Duration> {
        let (last_ms, ended) = self.last?;
        let since_ms = if ended {
            now_ms.saturating_sub(last_ms)
        } else {
            0
        };
        Some(Duration::from_millis(since_ms))
    }
}

/// The lines a hub has too: when a question began, how it ended, when its agent
/// went on, and who had allowed a call that was only seen to start.
pub(super) fn is_copied(event: &Event) -> bool {
    question_of(event).is_some()
}

pub(crate) fn question_of(event: &Event) -> Option<QuestionId> {
    match event {
        Event::Wait { question, .. }
        | Event::Resolved { question, .. }
        | Event::Resumed { question, .. }
        | Event::Proved { question, .. } => Some(*question),
        _ => None,
    }
}

fn outcome(handed: Handed) -> Outcome {
    match handed {
        Handed::Applied => Outcome::Applied,
        Handed::Started => Outcome::Started,
        Handed::Lost => Outcome::Lost,
        Handed::Unknown => Outcome::Unknown,
    }
}
