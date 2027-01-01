//! What waits to be sent to terminals, in the order it was typed.
//!
//! Each entry names the terminal it was typed for and goes only there. Order
//! is kept per terminal: a paste one terminal waits for does not hold back
//! what is typed into another.
use std::collections::VecDeque;

use crate::{
    effect::{Effect, Item, Phase, Why},
    world::{Dest, Slot, World},
};

/// More than a person types while a host answers; a stuck host must not grow
/// it without end.
pub const LIMIT: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Entry<T> {
    to: Slot<T>,
    item: Item,
    /// False for a paste the app still prepares.
    ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Outbox<T>(VecDeque<Entry<T>>);

impl<T> Default for Outbox<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T: Clone + PartialEq> Outbox<T> {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
    pub(crate) fn text(&self, all: &mut String) {
        for entry in &self.0 {
            match &entry.item {
                Item::Text(text) => all.push_str(text),
                // A release types nothing.
                Item::Key(stroke, Phase::Press | Phase::Repeat) => {
                    all.push_str(stroke.text.as_deref().unwrap_or_default());
                }
                Item::Key(..) | Item::Paste(_) => {}
            }
        }
    }
    pub(crate) fn push(&mut self, to: Slot<T>, item: Item, ready: bool) -> bool {
        if self.0.len() >= LIMIT {
            return false;
        }
        self.0.push_back(Entry { to, item, ready });
        true
    }
    pub(crate) fn holds_paste(&self, id: u64) -> bool {
        self.0.iter().any(|entry| entry.item == Item::Paste(id))
    }
    pub(crate) fn paste_ready(&mut self, id: u64) {
        for entry in &mut self.0 {
            if entry.item == Item::Paste(id) {
                entry.ready = true;
            }
        }
    }
    /// The paste failed; what was typed after it still goes out.
    pub(crate) fn paste_failed(&mut self, id: u64) {
        self.0.retain(|entry| entry.item != Item::Paste(id));
    }
    /// The answer to request `asked` names the terminal.
    pub(crate) fn answered(&mut self, asked: u64, target: &T) {
        for entry in &mut self.0 {
            if entry.to == Slot::Expected(asked) {
                entry.to = Slot::Known(target.clone());
            }
        }
    }

    /// Sends what can go now and refuses what no longer can.
    pub(crate) fn flush<C>(&mut self, world: &World<T>, out: &mut Vec<Effect<T, C>>) {
        let mut waiting: Vec<Slot<T>> = Vec::new();
        let mut kept = VecDeque::new();
        for entry in std::mem::take(&mut self.0) {
            let refused = match &entry.to {
                Slot::Expected(asked) if world.expects(*asked) => None,
                Slot::Expected(_) => Some(Why::SwitchFailed),
                Slot::Known(target) if world.reaches(target) => None,
                Slot::Known(_) => Some(Why::TerminalGone),
            };
            if let Some(why) = refused {
                // Nobody misses a release.
                if !matches!(entry.item, Item::Key(_, Phase::Release)) {
                    refuse(why, out);
                }
                continue;
            }
            let pending = matches!((&entry.to, &world.dest),
                (Slot::Known(target), Dest::Pending(live)) if target == live);
            match &entry.to {
                Slot::Known(target) if entry.ready && !pending && !waiting.contains(&entry.to) => {
                    out.push(Effect::Send(target.clone(), entry.item));
                }
                _ => {
                    waiting.push(entry.to.clone());
                    kept.push_back(entry);
                }
            }
        }
        self.0 = kept;
    }
}

/// One notice for a run of refusals with the same reason.
pub(crate) fn refuse<T: PartialEq, C>(why: Why, out: &mut Vec<Effect<T, C>>) {
    if !matches!(out.last(), Some(Effect::Refused(last)) if *last == why) {
        out.push(Effect::Refused(why));
    }
}
