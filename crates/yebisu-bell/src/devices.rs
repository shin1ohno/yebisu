//! The owner's devices, kept in `devices.json`. This store is the only truth
//! about who may do anything: the roster the origins check answers against, the
//! sessions of the phone-facing server and the list of push targets all follow
//! it, so a revocation is complete the moment [`Devices::forget`] returns.
//!
//! A device is never forgotten for being quiet. One that only receives pushes
//! may not call for weeks, and forgetting it would silence its owner.
//!
//! Based on the pinned fork's device store (see PROVENANCE.tsv).

use crate::{
    Error, Result,
    origin::Roster,
    paths::{self, StateDir},
    push::{PushDevice, PushDevices},
    random,
    record::Standing,
};
use removal::Removals;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::watch;
use yebisu_bell_core::{
    id::DeviceId,
    trust::{DeviceKeys, PublicKey},
};

mod endorsements;
mod push;
mod removal;

pub use endorsements::Endorsement;
pub use push::{PushEnvironment, PushTokens, Registration};
pub use removal::Unfinished;

const FILE: &str = "devices.json";
/// Far more than [`MAX_DEVICES`] need, about two kilobytes each.
const MAX_FILE: usize = 1024 * 1024;
/// One person's devices, with room for replaced ones. Every push goes to all.
pub const MAX_DEVICES: usize = 32;
/// How old the last contact on disk may grow before it is written again.
const CONTACT_SAVE_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Phone,
    Tablet,
    Watch,
}

impl DeviceKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Tablet => "tablet",
            Self::Watch => "watch",
        }
    }
}

/// How a phone vouched for its watch. The hub keeps it, so a satellite can see
/// for itself that a phone it trusts wanted this watch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voucher {
    /// The hub's challenge, base64url.
    pub nonce: String,
    /// The watch's name as it was signed.
    pub name: String,
    pub seal: PublicKey,
    /// Of the phone's presence key.
    pub signature: String,
}

/// A device somebody approved, before the store gives it an identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDevice {
    pub name: String,
    pub kind: DeviceKind,
    pub keys: DeviceKeys,
    /// The key its alerts are sealed to.
    pub seal: PublicKey,
    /// The phone that vouched for it; `None` when it was approved at the hub.
    pub enrolled_by: Option<DeviceId>,
    pub voucher: Option<Voucher>,
}

impl NewDevice {
    /// The keys must be three different ones, and only a watch cannot prove
    /// presence.
    pub fn check(&self) -> Result<()> {
        self.keys.check()?;
        let reused =
            self.seal == self.keys.everyday || Some(&self.seal) == self.keys.presence.as_ref();
        let watch_presence = self.kind == DeviceKind::Watch && self.keys.presence.is_some();
        // Only a watch is excused: a phone without the key could never allow what
        // needs presence, nor vouch for another device, and nobody would know why.
        let lacks_presence = self.kind != DeviceKind::Watch && self.keys.presence.is_none();
        if reused || watch_presence || lacks_presence {
            return Err(yebisu_bell_core::Error::Shape("device keys").into());
        }
        Ok(())
    }
}

/// One paired device as the store keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub device: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub keys: DeviceKeys,
    pub seal: PublicKey,
    pub paired_ms: u64,
    /// The last request this device proved to be its own. For display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_contact_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Registration>,
    /// The phone that vouched for this watch. Revoking the phone revokes it too:
    /// whoever held the phone may have enrolled a watch of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrolled_by: Option<DeviceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voucher: Option<Voucher>,
    /// For the linked hosts; the latest of each device that vouched for this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endorsements: Vec<Endorsement>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    v: u8,
    devices: Vec<Device>,
}

#[derive(Debug)]
struct Live {
    devices: Vec<Device>,
    /// The last contact each device has on disk.
    saved_contact: HashMap<DeviceId, u64>,
    removals: Removals,
}

#[derive(Debug)]
pub struct Devices {
    state: StateDir,
    live: Mutex<Live>,
    /// Held while writing, so the last writer writes the newest state. Never
    /// taken while holding `live`.
    disk: Mutex<()>,
    roster: watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>,
    push: watch::Sender<Arc<Vec<PushDevice>>>,
    /// Counts what linked hosts must hear of and the roster does not show.
    news: watch::Sender<u64>,
    /// See [`Devices::left_out`].
    left_out: Vec<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing in here panics halfway through a change.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Devices {
    /// Reads the store of `state_dir`; no file is an empty store. An unreadable
    /// one is an error: starting without the devices would look like a
    /// revocation of all of them. Blocking.
    pub fn load(state_dir: &Path) -> Result<Self> {
        Self::load_with(state_dir, &HashMap::new())
    }

    /// The same with the help of the record, which may know more about removals.
    pub(crate) fn load_with(
        state_dir: &Path,
        record: &HashMap<DeviceId, Standing>,
    ) -> Result<Self> {
        let state = StateDir::open(state_dir)?;
        let bytes = state.read(FILE, MAX_FILE)?;
        let mut devices = match bytes {
            None => Vec::new(),
            Some(bytes) => {
                let stored: Stored = serde_json::from_slice(&bytes)
                    .map_err(std::io::Error::from)
                    .map_err(paths::failed("understand", &state.path().join(FILE)))?;
                if stored.v != 1 {
                    return Err(yebisu_bell_core::Error::Version.into());
                }
                stored.devices
            }
        };
        let (removals, left_out) = Removals::sort_out(&state, &mut devices, record)?;
        let store = Self {
            state,
            live: Mutex::new(Live {
                saved_contact: contacts(&devices),
                devices,
                removals,
            }),
            disk: Mutex::new(()),
            roster: watch::Sender::default(),
            push: watch::Sender::default(),
            news: watch::Sender::default(),
            left_out,
        };
        store.publish(&lock(&store.live));
        Ok(store)
    }

    /// Who may answer. Replaced as a whole with every change.
    pub fn roster(&self) -> Roster {
        self.roster.subscribe()
    }

    /// The devices that should get alerts, with their tokens and sealing keys.
    /// It changes with every registration, also one with the same tokens.
    pub fn push_devices(&self) -> PushDevices {
        self.push.subscribe()
    }

    /// Every device, oldest first.
    pub fn list(&self) -> Vec<Device> {
        lock(&self.live).devices.clone()
    }

    pub fn get(&self, device: &DeviceId) -> Option<Device> {
        lock(&self.live)
            .devices
            .iter()
            .find(|known| &known.device == device)
            .cloned()
    }

    /// Stores an approved device before anybody can learn that it was approved.
    /// The same everyday key is the same device pairing again: it keeps its
    /// identifier and gets its new name and keys. Blocking.
    pub fn add(&self, new: NewDevice, now_ms: u64) -> Result<DeviceId> {
        self.enter(new, now_ms).map(|(device, _)| device)
    }

    /// [`Devices::add`], and what the store had of this device before, for
    /// [`Devices::take_back`].
    pub(crate) fn enter(&self, new: NewDevice, now_ms: u64) -> Result<(DeviceId, Option<Device>)> {
        new.check()?;
        let _order = lock(&self.disk);
        let mut devices = self.list();
        let again = devices
            .iter()
            .find(|known| known.keys.everyday == new.keys.everyday)
            .map(|known| known.device);
        // A phone may only renew a watch it enrolled itself.
        let owned = |known: &Device| known.enrolled_by == new.enrolled_by;
        if new.enrolled_by.is_some()
            && devices
                .iter()
                .any(|known| Some(known.device) == again && !owned(known))
        {
            return Err(Error::Refused("this key belongs to another device"));
        }
        if again.is_none() && devices.len() >= MAX_DEVICES {
            return Err(Error::Refused("too many paired devices"));
        }
        if let Some(phone) = new.enrolled_by
            && devices.iter().all(|known| known.device != phone)
        {
            // Removed a moment ago. Nobody may find its watch in the file, for
            // which the save of that removal may already be over.
            return Err(Error::NotFound("device"));
        }
        let device = match again {
            Some(device) => device,
            None => random::device()?,
        };
        enter(&mut devices, &new, device, now_ms);
        self.write(&devices)?;
        let mut live = lock(&self.live);
        // The change is made again on what is live now: somebody may have been
        // revoked while the file was written, and that must stay so.
        let is_there = |id: DeviceId| live.devices.iter().any(|known| known.device == id);
        if !again.is_none_or(is_there) || !new.enrolled_by.is_none_or(is_there) {
            drop(live);
            // The file has it already. If this fails, the removal goes on trying.
            self.write(&self.list())?;
            return Err(Error::NotFound("device"));
        }
        let before = enter(&mut live.devices, &new, device, now_ms);
        self.publish(&live);
        self.news.send_modify(|count| *count += 1);
        Ok((device, before))
    }

    /// Undoes [`Devices::enter`]; call [`Devices::save`] next. Who was revoked
    /// meanwhile stays revoked, and the watches of a phone are not touched.
    pub(crate) fn take_back(&self, device: &DeviceId, before: Option<Device>) {
        let mut live = lock(&self.live);
        let Some(at) = live
            .devices
            .iter()
            .position(|known| &known.device == device)
        else {
            return;
        };
        match before {
            Some(mut before) => {
                // What it registered since then is newer.
                before.push = live.devices[at].push.take().or(before.push);
                live.devices[at] = before;
            }
            None => {
                live.devices.remove(at);
                live.saved_contact.remove(device);
            }
        }
        self.publish(&live);
        self.news.send_modify(|count| *count += 1);
    }

    /// Replaces what `device` registered for pushes; call [`Devices::save`]
    /// next. A token another record holds moves here: it is the same phone
    /// paired again, which would otherwise get every notice twice.
    pub fn set_push(&self, device: &DeviceId, tokens: PushTokens, now_ms: u64) -> Result<()> {
        let mut live = lock(&self.live);
        if live.devices.iter().all(|known| &known.device != device) {
            return Err(Error::NotFound("device"));
        }
        for known in &mut live.devices {
            if &known.device == device {
                known.push = Registration::renew(known.push.take(), tokens.clone(), now_ms);
            } else if let Some(theirs) = &mut known.push {
                for token in tokens.all() {
                    theirs.tokens.drop_token(token);
                }
            }
        }
        self.publish(&live);
        Ok(())
    }

    /// Notes that `device` proved itself just now. Returns whether it is time to
    /// call [`Devices::save`]; only one caller a minute is told so.
    pub fn contact(&self, device: &DeviceId, now_ms: u64) -> bool {
        let mut live = lock(&self.live);
        let Some(known) = live
            .devices
            .iter_mut()
            .find(|known| &known.device == device)
        else {
            return false;
        };
        known.last_contact_ms = Some(now_ms);
        let due = live
            .saved_contact
            .get(device)
            .is_none_or(|saved| now_ms.abs_diff(*saved) >= CONTACT_SAVE_MS);
        if due {
            live.saved_contact.insert(*device, now_ms);
        }
        due
    }

    /// Writes what is live now. After a failure the live state stands, and the
    /// next successful save catches up. Blocking.
    pub fn save(&self) -> Result<()> {
        let _order = lock(&self.disk);
        self.write(&self.list())
    }

    fn write(&self, devices: &[Device]) -> Result<()> {
        self.write_removed()?;
        let content = serde_json::to_vec_pretty(&Stored {
            v: 1,
            devices: devices.to_vec(),
        })
        .map_err(|_| yebisu_bell_core::Error::Json)?;
        self.state.write_private(FILE, &content)?;
        let mut live = lock(&self.live);
        live.saved_contact = contacts(devices);
        live.removals.filed(devices);
        Ok(())
    }

    fn publish(&self, live: &Live) {
        let roster: HashMap<DeviceId, DeviceKeys> = live
            .devices
            .iter()
            .map(|known| (known.device, known.keys.clone()))
            .collect();
        self.roster.send_if_modified(|current| {
            let changed = **current != roster;
            if changed {
                *current = Arc::new(roster);
            }
            changed
        });
        let push: Vec<PushDevice> = live.devices.iter().filter_map(push::push_device).collect();
        self.push.send_if_modified(|current| {
            let changed = **current != push;
            if changed {
                *current = Arc::new(push);
            }
            changed
        });
    }
}

/// Adds the device, or renews the record it already has and returns the old one.
fn enter(
    devices: &mut Vec<Device>,
    new: &NewDevice,
    device: DeviceId,
    now_ms: u64,
) -> Option<Device> {
    let fresh = Device {
        device,
        name: new.name.clone(),
        kind: new.kind,
        keys: new.keys.clone(),
        seal: new.seal.clone(),
        paired_ms: now_ms,
        last_contact_ms: Some(now_ms),
        // Its tokens come again after pairing; the old ones are sealed for keys
        // the device no longer has.
        push: None,
        enrolled_by: new.enrolled_by,
        voucher: new.voucher.clone(),
        // They were for the keys it had.
        endorsements: Vec::new(),
    };
    match devices.iter_mut().find(|known| known.device == device) {
        Some(known) => Some(std::mem::replace(known, fresh)),
        None => {
            devices.push(fresh);
            None
        }
    }
}

fn contacts(devices: &[Device]) -> HashMap<DeviceId, u64> {
    devices
        .iter()
        .filter_map(|known| Some((known.device, known.last_contact_ms?)))
        .collect()
}

#[cfg(test)]
mod tests;
