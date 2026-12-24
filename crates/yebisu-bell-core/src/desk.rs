//! The desk: every question of one origin, and the only place where an answer
//! is accepted. It has no clock and does no IO. The caller owns it from one
//! task, passes monotonic time, writes what [`Decision::Commit`] says to disk,
//! hands the answer to the agent once, and reports back with [`Desk::settle`].
//!
//! A question leaves `Open` exactly once and never returns. Nothing in here
//! retries, so an answer reaches an agent at most once.

use crate::{
    Error, Result,
    answer::{Answer, Misfit, PartAnswer},
    card::Card,
    framed,
    id::{DeviceId, QuestionId, RequestId},
    trust::{DeviceKeys, Level},
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

/// Questions waiting at once. A host with more waiting agents than this keeps
/// the rest at the terminal and says so in its record.
pub const MAX_OPEN: usize = 256;
/// Closed questions kept, so a late answer learns why it came too late.
const MAX_CLOSED: usize = 1_024;
/// Decided requests kept, so a retried press gets its first result.
const MAX_DECIDED: usize = 4_096;

/// Why a question no longer takes an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Closed {
    /// A device answered it.
    Answered,
    /// Somebody answered at the terminal, or the agent went on by itself.
    AnsweredAtTerminal,
    Expired,
    /// The agent or its terminal is gone, or this program may have missed a change.
    Withdrawn,
    /// Not a question of this run.
    UnknownQuestion,
}

/// What became of one request. Every variant is final.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "detail")]
pub enum Outcome {
    /// The agent took the answer.
    Applied,
    /// Somebody at the terminal was faster; the agent dropped the answer.
    Lost,
    /// The channel broke after the hand-over. It is never retried.
    Unknown,
    Closed(Closed),
    /// The device saw something else than what is open.
    Changed,
    NotOffered,
    NeedsMoreTrust,
    Unauthorized,
    Malformed,
    /// The question lives on another host that cannot be reached now.
    HostUnreachable,
}

/// How the hand-over to the agent ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandOver {
    Applied,
    Lost,
    Unknown,
}

/// What the caller must do with an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Write `commit` to the record, sync it, hand it to the agent once, then [`Desk::settle`].
    Commit(Commit),
    /// Reply with this and do nothing else.
    Final(Outcome),
    /// The same press is being handed over now; reply when it settles.
    InProgress,
}

/// An accepted answer on its way to exactly one question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub question: QuestionId,
    pub device: DeviceId,
    pub request: RequestId,
    pub level: Level,
    pub answers: Vec<PartAnswer>,
    pub reply: Option<String>,
}

#[derive(Clone, Debug)]
enum State {
    Open,
    Committing {
        device: DeviceId,
        request: RequestId,
    },
    Closed(Closed),
}

#[derive(Clone, Debug)]
struct Entry {
    card: Card,
    expires_at: u64,
    state: State,
}

/// A press: who pressed, its number, and what exactly was signed.
type Press = (DeviceId, RequestId);

#[derive(Clone, Debug)]
struct Decided {
    content: [u8; 32],
    outcome: Option<Outcome>,
}

#[derive(Debug, Default)]
pub struct Desk {
    entries: HashMap<QuestionId, Entry>,
    /// Open and committing questions, oldest first.
    waiting: Vec<QuestionId>,
    closed: VecDeque<QuestionId>,
    decided: HashMap<Press, Decided>,
    decided_order: VecDeque<Press>,
}

impl Desk {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a question. `expires_at` is on the caller's monotonic clock.
    pub fn open(&mut self, card: Card, expires_at: u64) -> Result<()> {
        card.check()?;
        if self.entries.contains_key(&card.question) {
            return Err(Error::Shape("question identifier is not fresh"));
        }
        if self.waiting.len() >= MAX_OPEN {
            return Err(Error::Size("open questions"));
        }
        self.waiting.push(card.question);
        self.entries.insert(
            card.question,
            Entry {
                card,
                expires_at,
                state: State::Open,
            },
        );
        Ok(())
    }

    /// The questions a device can still answer, oldest first.
    pub fn open_cards(&self) -> impl Iterator<Item = &Card> {
        self.waiting
            .iter()
            .filter_map(|question| self.entries.get(question))
            .filter(|entry| matches!(entry.state, State::Open))
            .map(|entry| &entry.card)
    }

    pub fn is_open(&self, question: &QuestionId) -> bool {
        matches!(
            self.entries.get(question).map(|entry| &entry.state),
            Some(State::Open)
        )
    }

    /// Why a question is closed; `None` while it is open or being handed over.
    pub fn closed(&self, question: &QuestionId) -> Option<Closed> {
        match self.entries.get(question).map(|entry| &entry.state) {
            Some(State::Open | State::Committing { .. }) => None,
            Some(State::Closed(reason)) => Some(*reason),
            None => Some(Closed::UnknownQuestion),
        }
    }

    /// Closes a question that ended without a device: answered at the terminal,
    /// withdrawn or expired. One that is being handed over stays as it is; its
    /// hand-over reports the end. Returns whether this call closed it.
    pub fn close(&mut self, question: &QuestionId, reason: Closed) -> bool {
        match self.entries.get_mut(question) {
            Some(entry) if matches!(entry.state, State::Open) => {
                entry.state = State::Closed(reason);
                self.retire(*question);
                true
            }
            _ => false,
        }
    }

    /// Closes what has expired and returns it.
    pub fn expire(&mut self, now: u64) -> Vec<QuestionId> {
        let due: Vec<QuestionId> = self
            .waiting
            .iter()
            .filter(|question| {
                self.entries.get(question).is_some_and(|entry| {
                    matches!(entry.state, State::Open) && now >= entry.expires_at
                })
            })
            .copied()
            .collect();
        due.into_iter()
            .filter(|question| self.close(question, Closed::Expired))
            .collect()
    }

    /// Closes everything that is open, because a change may have been missed.
    pub fn withdraw_all(&mut self) -> Vec<QuestionId> {
        let open: Vec<QuestionId> = self.waiting.clone();
        open.into_iter()
            .filter(|question| self.close(question, Closed::Withdrawn))
            .collect()
    }

    /// Decides one answer. `keys` are the device's keys when it is paired and
    /// not revoked. The order of the checks is the contract's.
    pub fn decide(&mut self, answer: &Answer, keys: Option<&DeviceKeys>, now: u64) -> Decision {
        if answer.check().is_err() {
            return Decision::Final(Outcome::Malformed);
        }
        let signed = keys.is_some_and(|keys| answer.verify(keys).is_ok());
        if !signed {
            // Not remembered: an unauthenticated sender must not fill the memory
            // or claim a request number.
            return Decision::Final(Outcome::Unauthorized);
        }
        let press = (answer.device, answer.request);
        let content = framed::sha256(&answer.signed_bytes());
        if let Some(decided) = self.decided.get(&press) {
            if decided.content != content {
                return Decision::Final(Outcome::Malformed);
            }
            return decided
                .outcome
                .map_or(Decision::InProgress, Decision::Final);
        }
        self.expire(now);
        let outcome = match self.entries.get_mut(&answer.question) {
            None => Outcome::Closed(Closed::UnknownQuestion),
            Some(entry) => match &entry.state {
                State::Closed(reason) => Outcome::Closed(*reason),
                // Another press is ahead; whatever it does, this one is too late.
                State::Committing { .. } => Outcome::Closed(Closed::Answered),
                State::Open => match answer.fits(&entry.card) {
                    Err(Misfit::Changed) => Outcome::Changed,
                    Err(Misfit::NotOffered) => Outcome::NotOffered,
                    Err(Misfit::NeedsMoreTrust) => Outcome::NeedsMoreTrust,
                    Ok(()) => {
                        entry.state = State::Committing {
                            device: answer.device,
                            request: answer.request,
                        };
                        self.remember(press, content, None);
                        return Decision::Commit(Commit {
                            question: answer.question,
                            device: answer.device,
                            request: answer.request,
                            level: answer.level,
                            answers: answer.answers.clone(),
                            reply: answer.reply.clone(),
                        });
                    }
                },
            },
        };
        self.remember(press, content, Some(outcome));
        Decision::Final(outcome)
    }

    /// Reports how the hand-over of a committed question ended. Returns the
    /// final outcome for the device, or `None` when nothing was being handed over.
    pub fn settle(&mut self, question: &QuestionId, result: HandOver) -> Option<Outcome> {
        let entry = self.entries.get_mut(question)?;
        let State::Committing { device, request } = entry.state else {
            return None;
        };
        let (outcome, reason) = match result {
            HandOver::Applied => (Outcome::Applied, Closed::Answered),
            HandOver::Lost => (Outcome::Lost, Closed::AnsweredAtTerminal),
            HandOver::Unknown => (Outcome::Unknown, Closed::Withdrawn),
        };
        entry.state = State::Closed(reason);
        if let Some(decided) = self.decided.get_mut(&(device, request)) {
            decided.outcome = Some(outcome);
        }
        self.retire(*question);
        Some(outcome)
    }

    /// Remembers a decision of an earlier run, read back from the record, so a
    /// retry after a restart still gets its first result.
    pub fn restore(
        &mut self,
        device: DeviceId,
        request: RequestId,
        content: [u8; 32],
        outcome: Outcome,
    ) {
        self.remember((device, request), content, Some(outcome));
    }

    fn remember(&mut self, press: Press, content: [u8; 32], outcome: Option<Outcome>) {
        if self
            .decided
            .insert(press, Decided { content, outcome })
            .is_none()
        {
            self.decided_order.push_back(press);
        }
        // An entry still in progress is young, so the bound never reaches it
        // before it settles: MAX_OPEN is far below MAX_DECIDED.
        while self.decided_order.len() > MAX_DECIDED {
            if let Some(oldest) = self.decided_order.pop_front() {
                self.decided.remove(&oldest);
            }
        }
    }

    fn retire(&mut self, question: QuestionId) {
        self.waiting.retain(|waiting| *waiting != question);
        self.closed.push_back(question);
        while self.closed.len() > MAX_CLOSED {
            if let Some(oldest) = self.closed.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }
}
