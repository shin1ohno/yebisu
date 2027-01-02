//! What one host's questions are now: the latest state its worker read, and
//! the ledger of the answers to it. The book outlives a connection, so an
//! answer whose link was lost is settled by the next connection's reads.
//!
//! The lock is held for memory work only, never across a core call, so the
//! UI thread can take it in its poll.
use super::{
    journal::Unfinished,
    ledger::{Boot, Drawn, Entry, Ledger, NotSent, Task, Wrote},
    model::{Recommendation, Reply, Slot},
    notice::Blocked,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

static TICKETS: AtomicU64 = AtomicU64::new(1);

fn ticket() -> u64 {
    TICKETS.fetch_add(1, Ordering::Relaxed)
}

/// What the UI draws from: a copy, whole and of one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Snapshot {
    /// The connection `slots` were read on; `None` while there is none.
    pub(crate) boot: Option<Boot>,
    /// Every slot was read once: only then is a missing card no card.
    pub(crate) loaded: bool,
    /// Slots that are not free.
    pub(crate) slots: BTreeMap<u8, Arc<Slot>>,
    pub(crate) recommendations: BTreeMap<u8, Arc<Recommendation>>,
    /// Terminals that report `blocked`.
    pub(crate) blocked: Vec<Blocked>,
    pub(crate) answers: Vec<Entry>,
}

#[derive(Default)]
struct State {
    boot: Option<Boot>,
    /// The newest connection that was opened: an older one that comes late
    /// does not take its place.
    newest: u64,
    loaded: bool,
    slots: BTreeMap<u8, Arc<Slot>>,
    recommendations: BTreeMap<u8, Arc<Recommendation>>,
    blocked: Vec<Blocked>,
    ledger: Ledger,
    /// Grows with every change.
    changes: u64,
}

#[derive(Clone, Default)]
pub(crate) struct Book(Arc<Mutex<State>>);

impl Book {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state if it changed after `seen`, which moves past it.
    pub(crate) fn since(&self, seen: &mut u64) -> Option<Snapshot> {
        let state = self.lock();
        if state.changes == *seen {
            return None;
        }
        *seen = state.changes;
        Some(Snapshot {
            boot: state.boot.clone(),
            loaded: state.loaded,
            slots: state.slots.clone(),
            recommendations: state.recommendations.clone(),
            blocked: state.blocked.clone(),
            answers: state.ledger.entries().to_vec(),
        })
    }

    /// A new connection reads from nothing: no card of the old one stays.
    /// False when a newer one reads already, and nothing changes.
    pub(super) fn open(&self, boot: Boot) -> bool {
        let mut state = self.lock();
        if boot.link < state.newest {
            return false;
        }
        state.newest = boot.link;
        state.boot = Some(boot);
        state.loaded = false;
        state.slots.clear();
        state.recommendations.clear();
        state.blocked.clear();
        state.changes += 1;
        true
    }

    /// The connection `boot` ended. A newer one is left as it is.
    pub(super) fn close(&self, boot: &Boot) {
        let mut state = self.lock();
        state.ledger.link_lost(boot);
        if state.boot.as_ref() == Some(boot) {
            state.boot = None;
            state.loaded = false;
            state.slots.clear();
            state.recommendations.clear();
            state.blocked.clear();
        }
        state.changes += 1;
    }

    pub(super) fn loaded(&self, boot: &Boot) {
        self.with(boot, |state| !std::mem::replace(&mut state.loaded, true));
    }

    /// Slot `number` as read on `boot`, in a reading that began at `began`.
    pub(super) fn slot(&self, boot: &Boot, number: u8, slot: Slot, began: Instant) {
        self.with(boot, |state| {
            state
                .ledger
                .observe(boot, number, &slot, began, Instant::now());
            if slot.body == super::model::Body::Free {
                state.recommendations.remove(&number);
                state.slots.remove(&number);
            } else if state.slots.get(&number).map(Arc::as_ref) != Some(&slot) {
                state.slots.insert(number, Arc::new(slot));
            }
            true
        });
    }

    pub(super) fn recommendation(
        &self,
        boot: &Boot,
        number: u8,
        recommendation: Option<Recommendation>,
    ) {
        self.with(boot, |state| match recommendation {
            None => state.recommendations.remove(&number).is_some(),
            Some(next) => {
                let changed = state.recommendations.get(&number).map(Arc::as_ref) != Some(&next);
                if changed {
                    state.recommendations.insert(number, Arc::new(next));
                }
                changed
            }
        });
    }

    pub(super) fn blocked(&self, boot: &Boot, blocked: Vec<Blocked>) {
        self.with(boot, |state| {
            let changed = state.blocked != blocked;
            state.blocked = blocked;
            changed
        });
    }

    /// Changes the state of `boot`'s reading only; true from `change` counts
    /// as a change to draw.
    fn with(&self, boot: &Boot, change: impl FnOnce(&mut State) -> bool) {
        let mut state = self.lock();
        if state.boot.as_ref() == Some(boot) && change(&mut state) {
            state.changes += 1;
        }
    }

    /// Records an answer to be written and returns its ticket. `raw` is the
    /// card it was drawn from.
    pub(crate) fn queue(
        &self,
        answer_id: String,
        raw: Arc<str>,
        drawn: Drawn,
        reply: Reply,
    ) -> Option<u64> {
        let ticket = ticket();
        self.change(|ledger| {
            ledger
                .queue(ticket, answer_id, raw, drawn, reply)
                .then_some(ticket)
        })
    }

    /// Takes over the answers of an earlier run whose end is not known.
    pub(crate) fn adopt(&self, unfinished: impl IntoIterator<Item = Unfinished>) {
        self.change(|ledger| {
            for answer in unfinished {
                let received = answer.received;
                ledger.adopt(
                    ticket(),
                    answer.answer_id,
                    answer.drawn,
                    &answer.choice,
                    received,
                );
            }
        });
    }

    fn change<T>(&self, change: impl FnOnce(&mut Ledger) -> T) -> T {
        let mut state = self.lock();
        state.changes += 1;
        change(&mut state.ledger)
    }

    pub(super) fn begin(&self, ticket: u64, boot: &Boot) -> Option<Task> {
        self.change(|ledger| ledger.begin(ticket, boot))
    }

    pub(crate) fn wrote(&self, ticket: u64, wrote: Wrote) {
        self.change(|ledger| ledger.wrote(ticket, wrote, Instant::now()));
    }

    /// Settles a ticket no worker took.
    pub(crate) fn refuse(&self, ticket: u64, reason: NotSent) {
        self.change(|ledger| ledger.refuse(ticket, reason));
    }

    pub(super) fn begin_take_back(&self, ticket: u64) -> Option<(u8, Value, String)> {
        self.change(|ledger| ledger.begin_take_back(ticket))
    }

    pub(super) fn took_back(&self, ticket: u64, taken: bool) {
        self.change(|ledger| ledger.took_back(ticket, taken));
    }

    pub(super) fn to_fence(&self, boot: &Boot) -> Vec<(u64, Drawn)> {
        self.lock().ledger.to_fence(boot)
    }

    pub(super) fn fenced(&self, ticket: u64) {
        self.change(|ledger| ledger.fenced(ticket));
    }

    /// Marks written answers that nobody took in time.
    pub(crate) fn tick(&self, now: Instant) {
        let mut state = self.lock();
        if state.ledger.tick(now) {
            state.changes += 1;
        }
    }

    /// Slots that an answer waits on.
    pub(super) fn watched(&self) -> Vec<u8> {
        self.lock().ledger.watched()
    }

    /// Slots that hold something, for the regular reading.
    pub(super) fn held(&self) -> Vec<u8> {
        self.lock().slots.keys().copied().collect()
    }

    /// The version slot `number` was last read at, unless it was free.
    pub(super) fn version(&self, number: u8) -> Option<u64> {
        self.lock().slots.get(&number).map(|slot| slot.version)
    }

    /// Whether slot `number` is open and has no recommendation of its own.
    pub(super) fn wants_recommendation(&self, number: u8) -> bool {
        let state = self.lock();
        state
            .slots
            .get(&number)
            .and_then(|slot| slot.card())
            .is_some_and(|card| {
                !state
                    .recommendations
                    .get(&number)
                    .is_some_and(|made| made.is_for(card))
            })
    }

    /// The UI has shown and recorded this settled answer.
    pub(crate) fn done(&self, ticket: u64) {
        self.change(|ledger| ledger.remove(ticket));
    }
}

#[cfg(test)]
#[path = "book_tests.rs"]
mod tests;
