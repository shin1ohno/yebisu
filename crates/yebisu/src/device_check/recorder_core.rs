//! What each Herdr 2 worker published last. `qa.state` keeps one slot for the
//! whole app, but the workers of hidden hosts go on publishing, real ones among
//! them, and their spaces must neither be recorded nor pass for the shown
//! host's. Here every link has a slot of its own.
use super::tap;
use crate::terminal_view::TerminalView;
use serde_json::Value;
use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Links whose slots are kept, the newest ones.
const LINKS: usize = 16;

#[derive(Default)]
struct Slot {
    layout: Value,
    document: Value,
    /// Messages of the host that were read.
    heard: u64,
}

/// By the generation of the link, which no two links of the process share.
static SLOTS: Mutex<BTreeMap<u64, Slot>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// The link whose worker this thread is.
    static LINK: Cell<Option<u64>> = const { Cell::new(None) };
}

fn slots() -> MutexGuard<'static, BTreeMap<u64, Slot>> {
    SLOTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// This thread is the worker of the link `generation` from now on.
pub(crate) fn worker(generation: u64) {
    LINK.set(Some(generation));
}

fn publish(change: impl FnOnce(&mut Slot)) {
    let Some(link) = LINK.get().filter(|_| tap::recording()) else {
        return;
    };
    let mut slots = slots();
    change(slots.entry(link).or_default());
    if slots.len() > LINKS {
        slots.pop_first();
    }
}

/// The thread of the link `generation` read `count` messages of its host.
pub(crate) fn heard(generation: u64, count: usize) {
    if count == 0 || !tap::recording() {
        return;
    }
    let mut slots = slots();
    let slot = slots.entry(generation).or_default();
    slot.heard += u64::try_from(count).unwrap_or(0);
    if slots.len() > LINKS {
        slots.pop_first();
    }
}

/// The same for the worker this thread is.
pub(crate) fn worker_heard(count: usize) {
    if let Some(link) = LINK.get() {
        heard(link, count);
    }
}

pub(super) fn heard_from(generation: u64) -> Option<u64> {
    slots().get(&generation).map(|slot| slot.heard)
}

pub(crate) fn layout(value: &Value) {
    publish(|slot| slot.layout = value.clone());
}

/// More of the layout just published.
pub(crate) fn tree(extra: &Value) {
    publish(|slot| {
        if let (Value::Object(layout), Value::Object(extra)) = (&mut slot.layout, extra) {
            layout.extend(extra.clone());
        }
    });
}

pub(crate) fn document(value: &Value) {
    publish(|slot| slot.document = value.clone());
}

/// The layout and the document of the host `terminal` shows; null for a Herdr 1
/// host, and until its worker published one during the session.
pub(super) fn facts(terminal: &TerminalView) -> (Value, Value) {
    let slots = slots();
    let slot = slots
        .get(&terminal.link.generation)
        .filter(|_| terminal.core_mode);
    slot.map_or((Value::Null, Value::Null), |slot| {
        (slot.layout.clone(), slot.document.clone())
    })
}
