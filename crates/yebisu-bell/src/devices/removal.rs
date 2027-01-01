//! Removing a device. Its rights end in memory, before anything is written; but
//! a removal that only memory knows would be undone by the next start, and disks
//! do get full. So it stays unfinished work until the disk has it, twice: here,
//! and as a line in the host record, for which that one keeps room.
//!
//! A start believes whichever of the two remembers it. `devices.json` may be the
//! one of a backup, or the one that could not be written any more.

use super::{Device, Devices, Live, lock};
use crate::{
    Result,
    paths::{self, StateDir},
    record::Standing,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use yebisu_bell_core::id::DeviceId;

/// Every device that was removed, oldest first. The record is read back for some
/// weeks only, and linked hosts must hear of older ones as well.
const REMOVED: &str = "removed.json";
/// More than a person removes in a lifetime; the oldest go first.
const MAX_REMOVED: usize = 4_096;
const MAX_FILE: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Stored {
    v: u8,
    removed: Vec<DeviceId>,
}

/// The removed devices, and whether the disk has them.
#[derive(Debug, Default)]
pub(super) struct Removed {
    ids: Vec<DeviceId>,
    /// How often one was added, and how many of these the file has.
    added: u64,
    written: u64,
}

impl Removed {
    fn load(state: &StateDir) -> Result<Self> {
        let Some(bytes) = state.read(REMOVED, MAX_FILE)? else {
            return Ok(Self::default());
        };
        let stored: Stored = serde_json::from_slice(&bytes)
            .map_err(std::io::Error::from)
            .map_err(paths::failed("understand", &state.path().join(REMOVED)))?;
        if stored.v != 1 {
            return Err(yebisu_bell_core::Error::Version.into());
        }
        Ok(Self {
            ids: stored.removed,
            ..Self::default()
        })
    }

    fn add(&mut self, device: DeviceId) {
        if self.ids.contains(&device) {
            return;
        }
        self.ids.push(device);
        let many = self.ids.len().saturating_sub(MAX_REMOVED);
        self.ids.drain(..many);
        self.added += 1;
    }
}

/// A removed device that the disk does not know as removed everywhere yet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Leaving {
    device: DeviceId,
    name: String,
    /// `devices.json` does not list it any more.
    filed: bool,
    /// The record has its line.
    noted: bool,
}

/// The same for the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unfinished {
    pub device: DeviceId,
    pub name: String,
    /// Whether the next start knows of it. When it does not, the device gets all
    /// its rights back then.
    pub lasts: bool,
}

/// Removals, as the store keeps them.
#[derive(Debug, Default)]
pub(super) struct Removals {
    removed: Removed,
    leaving: Vec<Leaving>,
}

impl Removals {
    /// Finds out who in `devices` was removed in truth, and takes them out. Also
    /// returns their names.
    pub(super) fn sort_out(
        state: &StateDir,
        devices: &mut Vec<Device>,
        record: &HashMap<DeviceId, Standing>,
    ) -> Result<(Self, Vec<String>)> {
        let mut removed = Removed::load(state)?;
        let revoked = record
            .iter()
            .filter(|(_, standing)| **standing == Standing::Revoked);
        revoked.for_each(|(device, _)| removed.add(*device));
        // A device without its line in the record is one that the disk failed.
        let noted = |device: &DeviceId| record.get(device) != Some(&Standing::Paired);

        let gone: HashSet<DeviceId> = removed.ids.iter().copied().collect();
        let known: HashSet<DeviceId> = devices
            .iter()
            .map(|one| one.device)
            .filter(|device| !gone.contains(device))
            .collect();
        // A watch goes with its phone, whatever became of its own line.
        let stays = |one: &Device| {
            known.contains(&one.device) && one.enrolled_by.is_none_or(|by| known.contains(&by))
        };
        let (stay, out): (Vec<_>, Vec<_>) = std::mem::take(devices)
            .into_iter()
            .partition(|one| stays(one));
        *devices = stay;
        for one in devices.iter_mut() {
            one.endorsements.retain(|signed| known.contains(&signed.by));
        }

        let filed = |one: &Device| Leaving {
            device: one.device,
            name: one.name.clone(),
            filed: false,
            noted: noted(&one.device),
        };
        let mut leaving: Vec<Leaving> = out.iter().map(filed).collect();
        let owed = removed.ids.iter().filter(|device| {
            !noted(device) && leaving.iter().all(|known| &known.device != *device)
        });
        let owed: Vec<Leaving> = owed
            .map(|device| Leaving {
                device: *device,
                name: device.to_string(),
                filed: true,
                noted: false,
            })
            .collect();
        leaving.extend(owed);
        out.iter().for_each(|one| removed.add(one.device));
        let names = out.into_iter().map(|one| one.name).collect();
        Ok((Self { removed, leaving }, names))
    }

    /// Notes who has just lost every right.
    fn begin(&mut self, gone: &[Device]) {
        for one in gone {
            self.removed.add(one.device);
            self.leaving.push(Leaving {
                device: one.device,
                name: one.name.clone(),
                filed: false,
                noted: false,
            });
        }
    }

    /// `devices.json` lists `devices` now.
    pub(super) fn filed(&mut self, devices: &[Device]) {
        for leaving in &mut self.leaving {
            leaving.filed = devices.iter().all(|one| one.device != leaving.device);
        }
        self.leaving.retain(|one| !(one.filed && one.noted));
    }

    /// What has to be written into the file of removed devices, and the number
    /// for [`Removals::written`].
    pub(super) fn unwritten(&self) -> Option<(u64, Vec<DeviceId>)> {
        let removed = &self.removed;
        (removed.added != removed.written).then(|| (removed.added, removed.ids.clone()))
    }

    pub(super) fn written(&mut self, number: u64) {
        self.removed.written = self.removed.written.max(number);
    }
}

impl Devices {
    /// Takes every right away from `device` and from the watches it enrolled,
    /// at once and without waiting for the disk. Returns who was forgotten.
    /// Until [`Devices::save`] has worked and [`Devices::noted`] was told of the
    /// line in the record, it is one of [`Devices::unfinished`].
    #[must_use]
    pub fn forget(&self, device: &DeviceId) -> Vec<DeviceId> {
        let mut live = lock(&self.live);
        let gone = |known: &Device| &known.device == device || known.enrolled_by == Some(*device);
        let (out, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut live.devices)
            .into_iter()
            .partition(gone);
        live.devices = stay;
        live.removals.begin(&out);
        let forgotten: Vec<DeviceId> = out.iter().map(|known| known.device).collect();
        for known in &mut live.devices {
            // No host takes the word of a revoked device any more.
            known
                .endorsements
                .retain(|one| !forgotten.contains(&one.by));
        }
        live.saved_contact.retain(|id, _| !forgotten.contains(id));
        self.publish(&live);
        forgotten
    }

    /// The removals that are not on disk everywhere, oldest first.
    pub fn unfinished(&self) -> Vec<Unfinished> {
        let live = lock(&self.live);
        let leaving = live.removals.leaving.iter();
        leaving
            .map(|one| Unfinished {
                device: one.device,
                name: one.name.clone(),
                lasts: one.filed || one.noted,
            })
            .collect()
    }

    /// Whether `devices.json` may still list a removed device.
    pub(crate) fn is_behind(&self) -> bool {
        let live = lock(&self.live);
        live.removals.leaving.iter().any(|one| !one.filed)
    }

    /// Removed devices without their line in the record.
    pub(crate) fn unnoted(&self) -> Vec<DeviceId> {
        let live = lock(&self.live);
        let unnoted = live.removals.leaving.iter().filter(|one| !one.noted);
        unnoted.map(|one| one.device).collect()
    }

    /// The record has the lines of these removals.
    pub(crate) fn noted(&self, devices: &[DeviceId]) {
        let Live { removals, .. } = &mut *lock(&self.live);
        for leaving in &mut removals.leaving {
            leaving.noted |= devices.contains(&leaving.device);
        }
        removals.leaving.retain(|one| !(one.filed && one.noted));
    }

    /// Names of devices that `devices.json` had at the start of this run although
    /// they had been removed, as it does when it comes from a backup.
    pub(crate) fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// Every device that was removed, oldest first.
    #[cfg(test)]
    pub(crate) fn removed(&self) -> Vec<DeviceId> {
        lock(&self.live).removals.removed.ids.clone()
    }

    /// Writes the removed devices down before the list without them, so nobody is
    /// missing from both. Blocking; the caller holds the lock for writing.
    pub(super) fn write_removed(&self) -> Result<()> {
        let unwritten = lock(&self.live).removals.unwritten();
        let Some((number, removed)) = unwritten else {
            return Ok(());
        };
        let content = serde_json::to_vec_pretty(&Stored { v: 1, removed })
            .map_err(|_| yebisu_bell_core::Error::Json)?;
        self.state.write_private(REMOVED, &content)?;
        lock(&self.live).removals.written(number);
        Ok(())
    }
}
