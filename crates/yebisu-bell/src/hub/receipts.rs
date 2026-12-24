//! Which receipts are already in the record. Devices repeat a batch until it is
//! acknowledged, and a report that counted one twice would call it a push that
//! arrived twice.

use std::collections::{HashSet, VecDeque};
use yebisu_bell_core::{
    id::{DeviceId, PushId},
    record::{Event, Seen},
};

/// Receipts in one batch at most.
pub const MAX_RECEIPTS: usize = 256;
/// Receipts remembered. A device drops what was acknowledged, so only recent
/// ones come again.
const REMEMBERED: usize = 16_384;

/// What makes a receipt the same one: the device, the push and what it says.
pub type ReceiptKey = (DeviceId, PushId, Seen);

#[derive(Debug, Default)]
pub(super) struct Receipts {
    known: HashSet<ReceiptKey>,
    order: VecDeque<ReceiptKey>,
}

fn key(event: &Event) -> Option<ReceiptKey> {
    match event {
        Event::Receipt {
            push, device, seen, ..
        } => Some((*device, *push, *seen)),
        _ => None,
    }
}

impl Receipts {
    pub(super) fn keys(events: &[Event]) -> Vec<ReceiptKey> {
        events.iter().filter_map(key).collect()
    }

    /// The receipts of `device` nobody has written yet, each once.
    pub(super) fn unknown(&self, device: DeviceId, events: Vec<Event>) -> Vec<Event> {
        let mut batch = HashSet::new();
        events
            .into_iter()
            .filter(|event| {
                key(event).is_some_and(|key| {
                    key.0 == device && !self.known.contains(&key) && batch.insert(key)
                })
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.known.len()
    }

    pub(super) fn remember(&mut self, key: ReceiptKey) {
        if !self.known.insert(key) {
            return;
        }
        self.order.push_back(key);
        if self.order.len() > REMEMBERED
            && let Some(oldest) = self.order.pop_front()
        {
            self.known.remove(&oldest);
        }
    }
}
