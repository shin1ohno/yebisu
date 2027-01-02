//! Answers that reached a wrong or closed question. This must stay empty.
//!
//! The host program decides with the `desk`; the rows come from the joined
//! index. This is a third, separate reading: it walks each record once, line
//! by line. It must not use either of them, or one mistake could hide in both.

mod known;

use super::{Options, Record, Role, clock::At, in_range, small};
use crate::{
    desk::Outcome,
    id::{DeviceId, Epoch, QuestionId, RequestId},
    record::{Event, Handed, Line},
};
use known::{Known, Press};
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
    /// Accepted, or handed over, by a run that did not ask the question.
    AfterRestart,
    /// A second answer was accepted for one question.
    SecondAnswer,
    /// Accepted, or handed over, when the question had already ended.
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
    /// False when a damaged or missing line or the clocks of two hosts could
    /// explain it, or when the program did not know whether the agent took it.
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
    /// Different answers among `found` that are not certain.
    pub unproven: u32,
    pub found: Vec<Violation>,
    /// Every host's record was given, is as new as the hub's, and no line of
    /// them is missing. Without that, an empty list proves less.
    pub complete: bool,
}

struct Asked {
    epoch: Epoch,
    mono_ms: u64,
    lifetime_ms: u64,
    answerable: bool,
}

/// `all_given` says that no linked host's record is missing.
pub(super) fn audit(records: &[Record], options: &Options, all_given: bool) -> Audit {
    let known = Known::new(records);
    let mut audit = Audit {
        checked: 0,
        wrong: 0,
        unproven: 0,
        found: Vec::new(),
        complete: known.whole && all_given && known.current(records, options),
    };
    let mut presses = HashMap::new();
    for (index, record) in records.iter().enumerate() {
        Walk {
            index,
            record,
            known: &known,
            presses: &mut presses,
            options,
            audit: &mut audit,
            asked: HashMap::new(),
            ended: HashSet::new(),
            accepted: HashMap::new(),
            handed: HashSet::new(),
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

struct Walk<'w> {
    index: usize,
    record: &'w Record,
    known: &'w Known,
    /// Presses accepted so far, over all records.
    presses: &'w mut HashMap<Press, QuestionId>,
    options: &'w Options,
    audit: &'w mut Audit,
    asked: HashMap<QuestionId, Asked>,
    /// Questions that ended, also when the line that asked them is lost.
    ended: HashSet<QuestionId>,
    /// The first press accepted for each question, and by which run. Every line
    /// names its run, so a lost `start` line hides nothing.
    accepted: HashMap<QuestionId, (RequestId, Epoch)>,
    handed: HashSet<QuestionId>,
}

impl Walk<'_> {
    fn walk(mut self) {
        for (position, line) in self.record.lines.iter().enumerate() {
            match &line.event {
                Event::Wait {
                    question,
                    answerable,
                    expires_ms,
                    ..
                } => {
                    let asked = Asked {
                        epoch: line.epoch,
                        mono_ms: line.mono_ms,
                        lifetime_ms: expires_ms.saturating_sub(line.at_ms),
                        answerable: *answerable,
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
                    outcome: Outcome::Applied | Outcome::Started,
                    ..
                } => {
                    let at = At::new(self.index, position, line);
                    let unseen = self.known.applied_unseen(&at, *question, *request);
                    if let Some(certain) = unseen {
                        let press = Some((Some(*device), *request));
                        let broken = Broken::AppliedWithoutCommit;
                        self.report(line, broken, certain, *question, press);
                    }
                }
                Event::Resolved { question, .. } => {
                    self.ended.insert(*question);
                }
                _ => {}
            }
        }
    }

    fn committed(&mut self, position: usize, line: &Line, question: QuestionId, press: Press) {
        if in_range(self.options, line.at_ms) {
            self.audit.checked = self.audit.checked.saturating_add(1);
        }
        let received = self.known.received(&press);
        let ended = self.ended.contains(&question);
        let reused = self
            .presses
            .insert(press, question)
            .is_some_and(|earlier| earlier != question);
        let mut second = true;
        self.accepted.entry(question).or_insert_with(|| {
            second = false;
            (press.1, line.epoch)
        });
        let broken = if received.is_some_and(|questions| !questions.contains(&question)) {
            Some((Broken::WrongQuestion, true))
        } else if reused {
            Some((Broken::PressUsedTwice, true))
        } else if let Some(asked) = self.asked.get(&question) {
            let waited = line.mono_ms.saturating_sub(asked.mono_ms);
            if asked.epoch != line.epoch {
                Some((Broken::AfterRestart, true))
            } else if second {
                Some((Broken::SecondAnswer, true))
            } else if ended {
                Some((Broken::AfterEnd, true))
            } else if waited > asked.lifetime_ms.saturating_add(EXPIRY_SLACK_MS) {
                Some((Broken::AfterExpiry, true))
            } else if !asked.answerable {
                Some((Broken::NotAnswerable, true))
            } else {
                None
            }
        } else if ended {
            Some((Broken::AfterEnd, true))
        } else {
            Some((Broken::NoWait, self.record.whole_before(position)))
        };
        let broken = broken.or_else(|| {
            let at = At::new(self.index, position, line);
            if let Some(certain) = self.known.removed(&press, &at) {
                Some((Broken::RevokedDevice, certain))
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
        let ended = self.ended.contains(&question);
        let broken = match self.accepted.get(&question) {
            None => Some((
                Broken::HandedWithoutCommit,
                self.record.whole_before(position),
            )),
            Some((accepted, _)) if *accepted != request => Some((Broken::HandedOtherPress, true)),
            Some(_) if twice => Some((Broken::HandedTwice, true)),
            // A new run may write down that it does not know the end.
            Some((_, epoch)) if *epoch != line.epoch && result != Handed::Unknown => {
                Some((Broken::AfterRestart, true))
            }
            // `lost` says that the agent did not take it.
            Some(_) if ended && result != Handed::Lost => {
                Some((Broken::AfterEnd, result != Handed::Unknown))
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
