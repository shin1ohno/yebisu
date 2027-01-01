//! Staying below the size the owner allows, and below what the iPad has: the
//! oldest replay goes first, then the oldest text.
use super::{Store, disk::Disk as _, lock};
use crate::Result;
use std::collections::BTreeMap;
use yebisu_recall::{
    model::{HostId, Moment, TerminalUid},
    sync::FileName,
};

/// A file that is about to be fetched.
pub(crate) struct Room<'a> {
    pub(crate) host: HostId,
    pub(crate) name: &'a FileName,
    pub(crate) len: u64,
    pub(crate) to: Moment,
    /// This iPad's clock. Dates come from the hosts, and one that is ahead must
    /// not push out what the others have.
    pub(crate) now: Moment,
    /// The owner waits for it. Otherwise nothing newer goes for it.
    pub(crate) asked: bool,
    /// Terminals that are open.
    pub(crate) keep: &'a [TerminalUid],
}

struct Victim {
    host: HostId,
    name: FileName,
    to: Moment,
    stored: u64,
    /// The host has its text in another file by now.
    merged: bool,
}

/// What the app may keep in any case, in parts of what is left to others: on a
/// full iPad the recordings must not vanish altogether.
const LEAST: u64 = 4;
/// What goes when the disk had no room although it said so, of all stored.
const MORE: u64 = 50;

impl Room<'_> {
    fn is_for(&self, victim: &Victim) -> bool {
        let is_older = if victim.host == self.host {
            victim.to < self.to
        } else {
            victim.to.min(self.now) < self.to.min(self.now)
        };
        let text = matches!(self.name, FileName::Index { .. });
        match victim.name {
            FileName::Segment { uid, .. } => {
                !self.keep.contains(&uid) && (text || self.asked || is_older)
            }
            FileName::Index { .. } => text && (victim.merged || is_older),
        }
    }
}

impl Store {
    /// Deletes what must go so that a file fits. False when nothing may go for
    /// it; then nothing went.
    pub(crate) fn make_room(&self, room: &Room<'_>) -> Result<bool> {
        self.free(Some(room))
    }

    /// Gets below the limit, which may have been lowered, or the disk is fuller.
    pub(crate) fn trim(&self) -> Result<bool> {
        self.free(None)
    }

    /// Bytes that may be stored now, of which `stored` are.
    fn allowed(&self, stored: u64) -> u64 {
        let Ok(free) = self.disk.free(&self.root) else {
            return self.limit;
        };
        let own = stored.saturating_add(free).saturating_sub(self.reserve);
        self.limit.min(own.max(self.reserve / LEAST))
    }

    fn free(&self, room: Option<&Room<'_>>) -> Result<bool> {
        let _leaving = lock(&self.leaving);
        let was_full = self.disk.take_full();
        let stored = self.stored();
        let allowed = self.allowed(stored);
        let want = room.map_or(0, |room| room.len);
        let gone = {
            let mut inner = lock(&self.inner);
            let mut held: BTreeMap<HostId, u64> = inner
                .hosts
                .iter()
                .map(|(host, shelf)| (*host, shelf.stored))
                .collect();
            let stored: u64 = held.values().sum();
            let mut over = stored.saturating_add(want).saturating_sub(allowed);
            if was_full {
                over = over.max((stored / MORE).max(want).min(stored));
            }
            if over == 0 {
                return Ok(true);
            }
            let mut victims: Vec<Victim> = inner
                .hosts
                .iter()
                .flat_map(|(host, shelf)| {
                    let stored = shelf.catalog.items().filter(|(_, item)| item.stored > 0);
                    stored.map(|(name, item)| Victim {
                        host: *host,
                        merged: shelf.catalog.is_merged(&name),
                        name,
                        to: item.to,
                        stored: item.stored,
                    })
                })
                .filter(|victim| room.is_none_or(|room| room.is_for(victim)))
                .collect();
            let now = room.map_or(Moment(u64::MAX), |room| room.now);
            victims.sort_unstable_by_key(|one| {
                (
                    matches!(one.name, FileName::Index { .. }),
                    !one.merged,
                    one.to.min(now),
                    one.to,
                )
            });
            // What one host sends on its own takes from another one only what that
            // has beyond its share.
            let count = held.len().max(1) as u64;
            let share = allowed / count;
            let is_safe = |victim: &Victim, held: &BTreeMap<HostId, u64>| {
                room.is_some_and(|room| !room.asked && room.host != victim.host)
                    && held.get(&victim.host).is_none_or(|held| *held <= share)
            };
            // A little more replay than needed, so that this is not done for each
            // file. Text goes only for what is needed.
            let aim = over.saturating_add(allowed / 100);
            let mut freed = 0;
            victims.retain(|victim| {
                let text = matches!(victim.name, FileName::Index { .. });
                let goes = freed < over || (!text && freed + victim.stored <= aim);
                if !goes || is_safe(victim, &held) {
                    return false;
                }
                freed += victim.stored;
                if let Some(held) = held.get_mut(&victim.host) {
                    *held = held.saturating_sub(victim.stored);
                }
                true
            });
            if freed < over {
                return Ok(false);
            }
            for victim in &victims {
                let Some(shelf) = inner.hosts.get_mut(&victim.host) else {
                    continue;
                };
                if victim.merged {
                    shelf.catalog.remove(&victim.name);
                } else if let Some(item) = shelf.catalog.item_mut(&victim.name) {
                    item.stored = 0;
                }
            }
            for (host, stored) in held {
                if let Some(shelf) = inner.hosts.get_mut(&host)
                    && shelf.stored != stored
                {
                    shelf.stored = stored;
                    shelf.revision += 1;
                }
            }
            victims
        };
        for victim in gone {
            self.unlink(victim.host, &victim.name)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "room_tests.rs"]
mod tests;
