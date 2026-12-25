//! What earlier runs left behind. Questions never survive a restart, so every
//! wait that is still open in the record ends with the start of the next run.

use crate::hub::{REMEMBERED_RECEIPTS, ReceiptKey};
use std::collections::{BTreeMap, VecDeque};
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    id::{DeviceId, Digest, QuestionId, RequestId},
    record::{EndedBy, Event, Handed},
};

/// Decisions given back to the desk; it does not remember more.
const MAX_DECIDED: usize = 4_096;

/// A press that was decided before, so its retry gets the same result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decided {
    pub device: DeviceId,
    pub request: RequestId,
    /// SHA-256 of the signed bytes.
    pub content: [u8; 32],
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Default)]
pub struct Recovered {
    /// Oldest first.
    pub decided: Vec<Decided>,
    /// The lines that end every wait of earlier runs, to be written before the
    /// first question of this run.
    pub closing: Vec<Event>,
    /// The newest receipts, oldest first. Devices repeat those whose
    /// acknowledgement got lost.
    pub receipts: Vec<ReceiptKey>,
}

#[derive(Default)]
struct Unfinished {
    committed: Option<(DeviceId, RequestId, String)>,
    handed: Option<Handed>,
    decided: bool,
}

/// Follows the lines of earlier runs, oldest first.
#[derive(Default)]
pub(super) struct Recovery {
    open: BTreeMap<QuestionId, Unfinished>,
    decided: VecDeque<Decided>,
    receipts: VecDeque<ReceiptKey>,
}

impl Recovery {
    pub(super) fn take(&mut self, event: &Event) {
        match event {
            Event::Wait { question, .. } => {
                self.open.insert(*question, Unfinished::default());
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
            Event::AnswerDecided {
                question,
                device,
                request,
                content,
                outcome,
            } => {
                self.remember(*device, *request, content, *outcome);
                if let Some(wait) = self.open.get_mut(question)
                    && let Some((by, press, _)) = &wait.committed
                {
                    wait.decided |= (by, press) == (device, request);
                }
            }
            Event::Resolved { question, .. } => {
                self.open.remove(question);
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
        for (question, wait) in std::mem::take(&mut self.open) {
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
        Recovered {
            decided: self.decided.into(),
            closing,
            receipts: self.receipts.into(),
        }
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
