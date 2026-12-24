//! Answers that reached a wrong or closed question. This must stay empty.
//!
//! The host program decides with the `desk`; the rows come from the joined
//! index. This is a third, separate reading: it walks each record once, line
//! by line. It must not use either of them, or one mistake could hide in both.

use super::{Options, Record, Role, in_range, small};
use crate::{
    desk::Outcome,
    id::{DeviceId, HostId, QuestionId, RequestId},
    record::{Event, Handed, Line},
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// How much later than its lifetime an answer may be written down.
const EXPIRY_SLACK_MS: u64 = 1_000;

/// The rule a line breaks. One line is listed once, under the first that fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Broken {
    /// The device answered another question with this press.
    WrongQuestion,
    /// The same press was accepted for a second question.
    PressUsedTwice,
    /// No line says that this question was ever asked.
    NoWait,
    /// Accepted by a run that did not ask the question.
    AfterRestart,
    /// A second answer was accepted for one question.
    SecondAnswer,
    AfterEnd,
    AfterExpiry,
    /// Devices could only look at this question.
    NotAnswerable,
    RevokedDevice,
    /// No device is on record as having sent this answer.
    NeverReceived,
    /// Handed to the agent without having been accepted first.
    HandedWithoutCommit,
    /// Another press was handed over than the accepted one.
    HandedOtherPress,
    HandedTwice,
    /// The device was told `applied`, but nothing was accepted.
    AppliedWithoutCommit,
    /// The same question was asked twice.
    QuestionReused,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Violation {
    pub broken: Broken,
    /// False when a damaged or missing line could explain it.
    pub certain: bool,
    /// The host whose record has the line, and the line.
    pub record: String,
    pub seq: u64,
    pub at_ms: u64,
    pub question: QuestionId,
    pub request: Option<RequestId>,
    pub device: Option<DeviceId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audit {
    /// Accepted answers that were checked.
    pub checked: u32,
    /// Different answers among `found` that certainly broke a rule.
    pub wrong: u32,
    /// Different answers among `found` that damage could explain.
    pub unproven: u32,
    pub found: Vec<Violation>,
    /// Every host's record was given and no line of them is missing. Without
    /// that, an empty list proves less.
    pub complete: bool,
}

type Press = (DeviceId, RequestId);

/// What all records together say before the walk.
struct Known {
    /// The questions each press was received for.
    received: HashMap<Press, HashSet<QuestionId>>,
    committed: HashSet<(QuestionId, RequestId)>,
    /// Questions whose own host's record is here.
    home: HashSet<QuestionId>,
    /// Questions of hosts whose record is not here.
    foreign: HashSet<QuestionId>,
    whole: bool,
}

struct Asked {
    run: u32,
    mono_ms: u64,
    lifetime_ms: u64,
    answerable: bool,
    ended: bool,
}

/// `all_given` says that no linked host's record is missing.
pub(super) fn audit(records: &[Record], options: &Options, all_given: bool) -> Audit {
    let known = Known::new(records);
    let mut audit = Audit {
        checked: 0,
        wrong: 0,
        unproven: 0,
        found: Vec::new(),
        complete: known.whole && all_given && records.iter().any(|record| record.role == Role::Hub),
    };
    let mut presses = HashMap::new();
    for record in records {
        Walk {
            record,
            known: &known,
            presses: &mut presses,
            options,
            audit: &mut audit,
            run: 0,
            asked: HashMap::new(),
            accepted: HashMap::new(),
            handed: HashSet::new(),
            revoked: HashSet::new(),
        }
        .walk();
    }
    let answers = |certain| {
        let answers: HashSet<_> = audit
            .found
            .iter()
            .filter(|violation| violation.certain == certain)
            .map(|violation| (violation.question, violation.request))
            .collect();
        small(answers.len())
    };
    (audit.wrong, audit.unproven) = (answers(true), answers(false));
    audit
}

impl Known {
    fn new(records: &[Record]) -> Self {
        let mut known = Self {
            received: HashMap::new(),
            committed: HashSet::new(),
            home: HashSet::new(),
            foreign: HashSet::new(),
            whole: records.iter().all(Record::whole),
        };
        let mut asked: Vec<(QuestionId, HostId)> = Vec::new();
        let mut hosts = HashSet::new();
        for record in records {
            hosts.extend(record.host());
            for line in &record.lines {
                match &line.event {
                    Event::Wait { question, host, .. } => asked.push((*question, *host)),
                    Event::AnswerReceived {
                        question,
                        device,
                        request,
                        ..
                    } => {
                        known
                            .received
                            .entry((*device, *request))
                            .or_default()
                            .insert(*question);
                    }
                    Event::Committed {
                        question, request, ..
                    } => {
                        known.committed.insert((*question, *request));
                    }
                    _ => {}
                }
            }
        }
        for (question, host) in asked {
            if hosts.contains(&host) || hosts.is_empty() {
                known.home.insert(question);
            } else {
                known.foreign.insert(question);
            }
        }
        known
    }
}

struct Walk<'w> {
    record: &'w Record,
    known: &'w Known,
    /// Presses accepted so far, over all records.
    presses: &'w mut HashMap<Press, QuestionId>,
    options: &'w Options,
    audit: &'w mut Audit,
    run: u32,
    asked: HashMap<QuestionId, Asked>,
    /// The first press accepted for each question, and by which run.
    accepted: HashMap<QuestionId, (RequestId, u32)>,
    handed: HashSet<QuestionId>,
    revoked: HashSet<DeviceId>,
}

impl Walk<'_> {
    fn walk(mut self) {
        for (position, line) in self.record.lines.iter().enumerate() {
            match &line.event {
                Event::Start { .. } => self.run += 1,
                Event::Wait {
                    question,
                    answerable,
                    expires_ms,
                    ..
                } => {
                    let asked = Asked {
                        run: self.run,
                        mono_ms: line.mono_ms,
                        lifetime_ms: expires_ms.saturating_sub(line.at_ms),
                        answerable: *answerable,
                        ended: false,
                    };
                    if self.asked.contains_key(question) {
                        self.report(line, Broken::QuestionReused, true, *question, None);
                    } else {
                        self.asked.insert(*question, asked);
                    }
                }
                Event::Committed {
                    question,
                    device,
                    request,
                    ..
                } => self.committed(position, line, *question, (*device, *request)),
                Event::HandedOver {
                    question,
                    request,
                    result,
                } => self.handed(position, line, *question, *request, *result),
                Event::AnswerDecided {
                    question,
                    device,
                    request,
                    outcome: Outcome::Applied,
                    ..
                } => {
                    let accepted = self.known.committed.contains(&(*question, *request));
                    let elsewhere = self.known.foreign.contains(question);
                    if !accepted && !elsewhere {
                        let certain = self.known.whole && self.known.home.contains(question);
                        let press = Some((Some(*device), *request));
                        self.report(
                            line,
                            Broken::AppliedWithoutCommit,
                            certain,
                            *question,
                            press,
                        );
                    }
                }
                Event::Resolved { question, .. } => {
                    if let Some(asked) = self.asked.get_mut(question) {
                        asked.ended = true;
                    }
                }
                Event::DeviceRevoked { device } => {
                    self.revoked.insert(*device);
                }
                Event::DevicePaired { device, .. } => {
                    self.revoked.remove(device);
                }
                _ => {}
            }
        }
    }

    fn committed(&mut self, position: usize, line: &Line, question: QuestionId, press: Press) {
        if in_range(self.options, line.at_ms) {
            self.audit.checked = self.audit.checked.saturating_add(1);
        }
        let received = self.known.received.get(&press);
        let reused = self
            .presses
            .insert(press, question)
            .is_some_and(|earlier| earlier != question);
        let mut second = true;
        self.accepted.entry(question).or_insert_with(|| {
            second = false;
            (press.1, self.run)
        });
        let broken = if received.is_some_and(|questions| !questions.contains(&question)) {
            Some((Broken::WrongQuestion, true))
        } else if reused {
            Some((Broken::PressUsedTwice, true))
        } else if let Some(asked) = self.asked.get(&question) {
            let waited = line.mono_ms.saturating_sub(asked.mono_ms);
            if asked.run != self.run {
                Some((Broken::AfterRestart, true))
            } else if second {
                Some((Broken::SecondAnswer, true))
            } else if asked.ended {
                Some((Broken::AfterEnd, true))
            } else if waited > asked.lifetime_ms.saturating_add(EXPIRY_SLACK_MS) {
                Some((Broken::AfterExpiry, true))
            } else if !asked.answerable {
                Some((Broken::NotAnswerable, true))
            } else {
                None
            }
        } else {
            Some((Broken::NoWait, self.record.whole_before(position)))
        };
        let broken = broken.or_else(|| {
            if self.revoked.contains(&press.0) {
                Some((Broken::RevokedDevice, true))
            } else if received.is_none() {
                Some((Broken::NeverReceived, self.audit.complete))
            } else {
                None
            }
        });
        if let Some((broken, certain)) = broken {
            let press = Some((Some(press.0), press.1));
            self.report(line, broken, certain, question, press);
        }
    }

    fn handed(
        &mut self,
        position: usize,
        line: &Line,
        question: QuestionId,
        request: RequestId,
        result: Handed,
    ) {
        let twice = !self.handed.insert(question);
        let broken = match self.accepted.get(&question) {
            None => Some((
                Broken::HandedWithoutCommit,
                self.record.whole_before(position),
            )),
            Some((accepted, _)) if *accepted != request => Some((Broken::HandedOtherPress, true)),
            Some(_) if twice => Some((Broken::HandedTwice, true)),
            // A new run may write down that it does not know the end.
            Some((_, run)) if *run != self.run && result != Handed::Unknown => {
                Some((Broken::AfterRestart, true))
            }
            Some(_) => None,
        };
        if let Some((broken, certain)) = broken {
            self.report(line, broken, certain, question, Some((None, request)));
        }
    }

    fn report(
        &mut self,
        line: &Line,
        broken: Broken,
        certain: bool,
        question: QuestionId,
        press: Option<(Option<DeviceId>, RequestId)>,
    ) {
        if in_range(self.options, line.at_ms) {
            self.audit.found.push(Violation {
                broken,
                certain,
                record: self.record.name.clone(),
                seq: line.seq,
                at_ms: line.at_ms,
                question,
                request: press.map(|(_, request)| request),
                device: press.and_then(|(device, _)| device),
            });
        }
    }
}
