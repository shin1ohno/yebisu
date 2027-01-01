//! One answer, from the press to the agent's own record of it
//! (docs/answer-deck.md, "Answer sequence").
//!
//! An answer names what was on the screen (`Drawn`) and carries a random
//! mark of its own (`answer_id`). `begin` hands an entry out for writing
//! once, only to the connection it was drawn from, so no answer is ever
//! written twice, on another connection or against another version.
//! Everything after that is read from the slot, never assumed, and only the
//! own mark in it means this answer.
use super::{
    model::{Body, Given, Reply, Settled, Slot, Why},
    parse,
};
use serde_json::{Map, Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a written answer may go without the helper taking it.
pub(crate) const DELIVERY: Duration = Duration::from_secs(5);
/// Answers one host's ledger holds; the UI takes the settled ones out.
const MAX_ENTRIES: usize = 512;

/// One connection to one core. Document versions are valid only on the
/// connection they were read on: a damaged or restored store starts them
/// again under the same core id. `link` is unique in the process.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Boot {
    pub(crate) core: String,
    pub(crate) link: u64,
}

/// Exactly what a card on the screen was drawn from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Drawn {
    pub(crate) host: String,
    pub(crate) boot: Boot,
    pub(crate) slot: u8,
    pub(crate) version: u64,
    pub(crate) id: String,
    /// Of the card string that was parsed and drawn.
    pub(crate) digest: String,
}

impl Drawn {
    /// Whether `slot` holds this question with these words.
    pub(crate) fn same_card(&self, slot: &Slot) -> bool {
        slot.card()
            .is_some_and(|card| card.id == self.id && card.digest == self.digest)
    }

    /// Whether `slot`, read on `boot`, is what was drawn.
    pub(crate) fn holds(&self, boot: &Boot, slot: &Slot) -> bool {
        *boot == self.boot && slot.version == self.version && self.same_card(slot)
    }
}

/// Why nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotSent {
    /// The connection the card was drawn from is gone.
    OldLink,
    /// The connection ended, and the write is known not to have landed.
    LinkLost,
    /// The slot could not be read again before the write.
    ReadFailed,
    /// herdr-core refused the write for another reason than its version.
    Refused,
    /// Too many answers waited.
    Busy,
    /// The device could not record the answer, so it was not sent.
    Record,
    /// The app left the screen and had no time to send it.
    Left,
    /// It was given before the app was started again: it may have been
    /// written, and it is void now.
    Earlier,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// Waits for the worker; nothing was written.
    Queued,
    /// Handed to the worker.
    Writing,
    /// herdr-core took the write.
    Sent,
    /// Written, and not confirmed within `DELIVERY`. It may still arrive.
    Late,
    /// No reply to the write: written or not, nobody knows until a read
    /// settles it. Never written again.
    Unknown,
    /// The helper claimed it and gives it to the agent: it is delivered.
    /// What the agent's record shows of it can come much later.
    Received,
    /// The agent's record shows it was used.
    Applied,
    /// It had no effect: another decision came first, or nobody was there.
    Superseded(Why),
    /// Nothing was written: the slot no longer held the drawn question.
    Changed,
    /// Nothing was written.
    NotSent(NotSent),
    /// The helper could not use it and asks again.
    Returned,
    /// The owner took it back before the helper claimed it.
    TakenBack,
    /// The slot went on to something else before a receipt was seen.
    Unseen,
}

impl State {
    /// Nobody knows yet whether the agent has it.
    pub(crate) fn on_the_way(self) -> bool {
        !self.settled() && self != Self::Received
    }

    /// No later read changes it.
    pub(crate) fn settled(self) -> bool {
        matches!(
            self,
            Self::Applied
                | Self::Superseded(_)
                | Self::Changed
                | Self::NotSent(_)
                | Self::Returned
                | Self::TakenBack
                | Self::Unseen
        )
    }

    /// Its word in the record on the device, and in `qa.state`.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Writing => "writing",
            Self::Sent => "sent",
            Self::Late => "not_confirmed",
            Self::Unknown => "unknown",
            Self::Received => "received",
            Self::Applied => "applied",
            Self::Superseded(_) => "superseded",
            Self::Changed => "changed",
            Self::NotSent(_) => "not_sent",
            Self::Returned => "returned",
            Self::TakenBack => "taken_back",
            Self::Unseen => "unseen",
        }
    }
}

/// How the write itself ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wrote {
    Accepted,
    Conflict,
    Nothing(NotSent),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) ticket: u64,
    /// This answer's own mark.
    pub(crate) answer_id: String,
    pub(crate) drawn: Drawn,
    pub(crate) reply: Reply,
    pub(crate) state: State,
    /// Whether the helper's `received` was seen.
    pub(crate) received: bool,
    /// It was seen and recorded by an earlier run of the app.
    pub(crate) told: bool,
    /// The digest the host's own record names for this answer.
    pub(crate) confirmed: Option<String>,
    /// The card string, to write the question again; `None` for an entry of
    /// an earlier run of the app.
    raw: Option<Arc<str>>,
    /// A take-back is under way.
    taking_back: bool,
    /// One was written, or may have been: an open question then means that
    /// it was taken back.
    asked_back: bool,
    /// When herdr-core took the write, or a read found it there.
    since: Option<Instant>,
}

impl Entry {
    /// The owner can still ask for it back.
    pub(crate) fn can_take_back(&self) -> bool {
        self.state == State::Late && self.raw.is_some() && !self.taking_back
    }

    /// From an earlier run of the app: no card of it is held.
    pub(crate) fn is_earlier(&self) -> bool {
        self.raw.is_none()
    }
}

/// An answer to be written, as the worker gets it.
#[derive(Clone, Debug)]
pub(crate) struct Task {
    pub(crate) answer_id: String,
    pub(crate) drawn: Drawn,
    pub(crate) reply: Reply,
}

/// The answers of one host, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ledger {
    entries: Vec<Entry>,
}

impl Ledger {
    /// Records an answer to be written. False, and nothing is recorded, when
    /// the ledger is full or the same question already has one on its way.
    pub(crate) fn queue(
        &mut self,
        ticket: u64,
        answer_id: String,
        raw: Arc<str>,
        drawn: Drawn,
        reply: Reply,
    ) -> bool {
        if self.entries.len() >= MAX_ENTRIES || self.waits_on(&drawn.id) {
            return false;
        }
        self.entries.push(Entry {
            ticket,
            answer_id,
            drawn,
            reply,
            state: State::Queued,
            received: false,
            told: false,
            confirmed: None,
            raw: Some(raw),
            taking_back: false,
            asked_back: false,
            since: None,
        });
        true
    }

    /// An answer of an earlier run whose end was never recorded.
    /// `received` when its receipt was seen: it only waits for its end.
    pub(crate) fn adopt(
        &mut self,
        ticket: u64,
        answer_id: String,
        drawn: Drawn,
        choice: &str,
        received: bool,
    ) {
        if self
            .entries
            .iter()
            .any(|entry| entry.answer_id == answer_id)
        {
            return;
        }
        self.entries.push(Entry {
            ticket,
            answer_id,
            drawn,
            reply: Reply::choice(choice, None),
            state: if received {
                State::Received
            } else {
                State::Unknown
            },
            received,
            told: received,
            confirmed: None,
            raw: None,
            taking_back: false,
            asked_back: false,
            since: None,
        });
    }

    /// The question has an answer that is not settled: it cannot be answered
    /// again.
    pub(crate) fn waits_on(&self, id: &str) -> bool {
        self.entries
            .iter()
            .any(|entry| !entry.state.settled() && entry.drawn.id == id)
    }

    /// The one way to a write: `ticket` for the connection it was drawn
    /// from, once. Another connection settles it as not sent.
    pub(crate) fn begin(&mut self, ticket: u64, boot: &Boot) -> Option<Task> {
        let entry = self.entry(ticket)?;
        if entry.state != State::Queued {
            return None;
        }
        if entry.drawn.boot != *boot {
            entry.state = State::NotSent(NotSent::OldLink);
            return None;
        }
        entry.state = State::Writing;
        Some(Task {
            answer_id: entry.answer_id.clone(),
            drawn: entry.drawn.clone(),
            reply: entry.reply.clone(),
        })
    }

    pub(crate) fn wrote(&mut self, ticket: u64, wrote: Wrote, now: Instant) {
        let Some(entry) = self.entry(ticket) else {
            return;
        };
        if entry.state != State::Writing {
            return;
        }
        entry.state = match wrote {
            Wrote::Accepted => {
                entry.since = Some(now);
                State::Sent
            }
            Wrote::Conflict => State::Changed,
            Wrote::Nothing(reason) => State::NotSent(reason),
            Wrote::Unknown => State::Unknown,
        };
    }

    /// Settles an answer that never reached a worker.
    pub(crate) fn refuse(&mut self, ticket: u64, reason: NotSent) {
        if let Some(entry) = self.entry(ticket)
            && entry.state == State::Queued
        {
            entry.state = State::NotSent(reason);
        }
    }

    /// Hands out the question of an unconfirmed answer, to be written over
    /// the answer once: its slot, its document and this answer's mark.
    pub(crate) fn begin_take_back(&mut self, ticket: u64) -> Option<(u8, Value, String)> {
        let entry = self.entry(ticket).filter(|entry| entry.can_take_back())?;
        entry.taking_back = true;
        entry.asked_back = true;
        let document = parse::open_document(&entry.drawn.id, entry.raw.as_deref()?);
        Some((entry.drawn.slot, document, entry.answer_id.clone()))
    }

    /// herdr-core took the question over the answer (`true`), or certainly
    /// did not (`false`). An unknown outcome is told by the next read.
    pub(crate) fn took_back(&mut self, ticket: u64, taken: bool) {
        if let Some(entry) = self.entry(ticket)
            && !entry.state.settled()
        {
            if taken {
                entry.state = State::TakenBack;
            } else {
                entry.taking_back = false;
            }
        }
    }

    /// The connection `boot` ended.
    pub(crate) fn link_lost(&mut self, boot: &Boot) {
        for entry in &mut self.entries {
            if entry.drawn.boot != *boot {
                continue;
            }
            match entry.state {
                State::Queued => entry.state = State::NotSent(NotSent::LinkLost),
                State::Writing => entry.state = State::Unknown,
                _ => {}
            }
        }
    }

    /// The unknown writes that a read on `boot` cannot settle: their
    /// connection is gone, and what it had sent may still land. The question
    /// has to be written over itself first (`Worker::fence`).
    pub(crate) fn to_fence(&self, boot: &Boot) -> Vec<(u64, Drawn)> {
        self.entries
            .iter()
            .filter(|entry| entry.state == State::Unknown && entry.drawn.boot != *boot)
            .map(|entry| (entry.ticket, entry.drawn.clone()))
            .collect()
    }

    /// The question was written over the version just read, so the lost write
    /// can never land.
    pub(crate) fn fenced(&mut self, ticket: u64) {
        if let Some(entry) = self.entry(ticket)
            && entry.state == State::Unknown
        {
            entry.state = State::NotSent(if entry.is_earlier() {
                NotSent::Earlier
            } else {
                NotSent::LinkLost
            });
        }
    }

    /// Slot `number` was read on `boot`; the reading began at `began`.
    pub(crate) fn observe(
        &mut self,
        boot: &Boot,
        number: u8,
        slot: &Slot,
        began: Instant,
        now: Instant,
    ) {
        for entry in &mut self.entries {
            if entry.drawn.slot == number
                && !matches!(entry.state, State::Queued | State::Writing)
                && !entry.state.settled()
            {
                entry.observe(boot, slot, began, now);
            }
        }
    }

    /// Written answers nobody confirmed in time.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if entry.state == State::Sent
                && entry
                    .since
                    .is_some_and(|since| now.saturating_duration_since(since) >= DELIVERY)
            {
                entry.state = State::Late;
                changed = true;
            }
        }
        changed
    }

    /// The slots an unsettled answer waits on.
    pub(crate) fn watched(&self) -> Vec<u8> {
        self.entries
            .iter()
            .filter(|entry| !entry.state.settled())
            .map(|entry| entry.drawn.slot)
            .collect()
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn remove(&mut self, ticket: u64) {
        self.entries.retain(|entry| entry.ticket != ticket);
    }

    fn entry(&mut self, ticket: u64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.ticket == ticket)
    }
}

impl Entry {
    fn observe(&mut self, boot: &Boot, slot: &Slot, began: Instant, now: Instant) {
        if matches!(slot.body, Body::Unreadable(_)) {
            return;
        }
        if slot.id() != Some(self.drawn.id.as_str()) {
            self.state = State::Unseen;
            return;
        }
        let Some(settled) = slot.settled() else {
            return self.observe_open(boot, slot, began);
        };
        if settled.answer_id.as_deref() != Some(self.answer_id.as_str()) {
            // Somebody else's answer, or the terminal's: this one did
            // nothing.
            let why = match &slot.body {
                Body::Superseded(_, why) => *why,
                _ => Why::Unsaid,
            };
            self.state = State::Superseded(why);
            return;
        }
        self.confirm(&slot.body, settled, now);
    }

    /// The question is open although an answer to it was written, or may
    /// have been.
    fn observe_open(&mut self, boot: &Boot, slot: &Slot, began: Instant) {
        // Another connection read it before the write was there.
        if self.since.is_some_and(|since| began < since) {
            return;
        }
        self.state = match self.state {
            State::Unknown if !self.drawn.same_card(slot) => State::Changed,
            // The core reads and writes in the order of one connection, so
            // the write that got no reply was not taken. On another
            // connection it may still land: `to_fence`.
            State::Unknown if *boot == self.drawn.boot => State::NotSent(NotSent::LinkLost),
            State::Unknown => return,
            _ if self.asked_back => State::TakenBack,
            _ => State::Returned,
        };
    }

    /// The slot names this very answer.
    fn confirm(&mut self, body: &Body, settled: &Settled, now: Instant) {
        self.confirmed = settled.digest.clone().or(self.confirmed.take());
        self.state = match body {
            Body::Received(_) => {
                self.received = true;
                State::Received
            }
            Body::Applied(_) => {
                self.received = true;
                State::Applied
            }
            Body::Superseded(_, why) => State::Superseded(*why),
            // Whatever became of a take-back, the answer stands: it can be
            // asked back again.
            Body::Answered(_) if self.taking_back => {
                self.taking_back = false;
                self.state
            }
            _ if self.state == State::Unknown => {
                self.since = Some(now);
                State::Sent
            }
            _ => self.state,
        };
    }
}

/// The document an answer writes over the slot it was drawn from. The only
/// place that shapes it: the worker writes what this returns.
pub(crate) fn document(task: &Task) -> Value {
    let reply = &task.reply;
    let mut answer = Map::new();
    answer.insert("choice".into(), reply.choice.as_str().into());
    if let Some(text) = &reply.text {
        answer.insert("text".into(), text.as_str().into());
    }
    if !reply.answers.is_empty() {
        let answers = reply
            .answers
            .iter()
            .map(|Given { options, text }| json!({"options": options, "text": text}));
        answer.insert("answers".into(), answers.collect::<Vec<_>>().into());
    }
    json!({
        "v": 2,
        "id": task.drawn.id,
        "state": "answered",
        "answer_id": task.answer_id,
        "shown_digest": task.drawn.digest,
        "from": "yebisu",
        "answer": answer,
    })
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
