//! The satellite's side of a membership, in `link.json`: its hub, and the
//! devices whose answers count on this host.
//!
//! The hub says which devices are paired, but it cannot give one a right here:
//! otherwise whoever took over the hub could let a key of their own allow every
//! command on every host. So an answer counts when its device
//!
//! - was paired when the owner joined this host, or was accepted since with
//!   `yebisu-bell devices accept` on this host; or
//! - is the first one of a hub that had none when this host joined; or
//! - is a watch that such a phone vouched for with its presence key;
//!
//! and the hub still lists it. What the hub takes back is gone for good. Without
//! a link nothing counts, so a device that was revoked meanwhile cannot answer
//! before this host has heard of it.

use super::{
    Error as Refused, JoinCode, book,
    dial::{Caller, Target, dial, target},
    wire::{Known, Listed},
};
use crate::{
    Error, Result,
    auth::Age,
    clock::Clock,
    config::Identity,
    devices::DeviceKind,
    origin::Roster,
    paths::{self, StateDir},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::watch;
use yebisu_bell_core::{
    id::{DeviceId, HostId},
    record::Event,
    trust::DeviceKeys,
};

const FILE: &str = "link.json";
const MAX_FILE: usize = 256 * 1024;
/// Vouchers of revoked watches that are remembered.
const MAX_GONE: usize = 256;
const MAX_ADDRESSES: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Trusted {
    device: DeviceId,
    keys: DeviceKeys,
}

/// The hub of this host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joined {
    v: u8,
    pub hub: HostId,
    pub hub_name: String,
    /// What the hub's owner knows this host as. Nothing else is shown there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    called: Option<String>,
    /// SHA-256 of its certificate authority.
    fingerprint: [u8; 32],
    /// What the hub says now.
    addresses: Vec<String>,
    /// Those of the join code. One of them worked once, and the hub may not know
    /// it, for example behind a forwarded port.
    first: Vec<String>,
    pub joined_ms: u64,
    /// The hub has the lines of this host's record up to this one.
    lines_sent: u64,
    trusted: Vec<Trusted>,
    /// The hub had no device when this host joined, so the first one it names is
    /// taken as the owner's. This happens once.
    awaits_first: bool,
    /// The vouchers that count now, by their nonces, and those that never will
    /// again because their watches were revoked.
    vouched: Vec<String>,
    gone: Vec<String>,
}

/// A device of the hub, for the person at this host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubDevice {
    pub device: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    /// Whether its answers count on this host.
    pub accepted: bool,
}

/// A device whose answers count here from now on, for the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub(crate) device: DeviceId,
    pub(crate) kind: DeviceKind,
}

impl Accepted {
    /// Its line in this host's record.
    pub(crate) fn line(self) -> Event {
        Event::DevicePaired {
            device: self.device,
            kind: self.kind.name().to_owned(),
        }
    }
}

/// What came of a list of the hub.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct News {
    /// [`Membership::save`] has something to write.
    pub(super) changed: bool,
    pub(super) accepted: Option<Accepted>,
}

#[derive(Default)]
struct Live {
    joined: Option<Joined>,
    /// The hub's last list.
    listed: Vec<Listed>,
    online: bool,
}

pub(crate) struct Membership {
    state: StateDir,
    live: Mutex<Live>,
    /// Held while writing, so the last writer writes the newest state.
    disk: Mutex<()>,
    roster: watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>,
    /// The name in this host's own configuration, and the one it goes by.
    own_name: String,
    name: watch::Sender<String>,
    /// Counts joins and leaves.
    changes: watch::Sender<u64>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Membership {
    /// Blocks on the disk.
    pub(crate) fn load(state: &StateDir, own_name: &str) -> Result<Self> {
        let joined = match state.read(FILE, MAX_FILE)? {
            None => None,
            Some(bytes) => {
                let joined: Option<Joined> = serde_json::from_slice(&bytes).ok();
                let joined = joined.filter(|joined| joined.v == 1).ok_or_else(|| {
                    let source = io::Error::new(io::ErrorKind::InvalidData, "it is damaged");
                    paths::failed("use", &state.path().join(FILE))(source)
                })?;
                Some(joined)
            }
        };
        let called = joined.as_ref().and_then(|joined| joined.called.clone());
        Ok(Self {
            state: state.clone(),
            own_name: own_name.to_owned(),
            name: watch::Sender::new(called.unwrap_or_else(|| own_name.to_owned())),
            live: Mutex::new(Live {
                joined,
                ..Live::default()
            }),
            disk: Mutex::default(),
            roster: watch::Sender::new(Arc::default()),
            changes: watch::Sender::new(0),
        })
    }

    pub(crate) fn current(&self) -> Option<Joined> {
        lock(&self.live).joined.clone()
    }

    /// Whose answers count at this moment.
    pub(crate) fn roster(&self) -> Roster {
        self.roster.subscribe()
    }

    /// What this host is called on its cards.
    pub(crate) fn name(&self) -> watch::Receiver<String> {
        self.name.subscribe()
    }

    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Uses a join code. Every device that is paired now is trusted from now on.
    pub(crate) async fn join(
        self: &Arc<Self>,
        identity: &Identity,
        code: &str,
        clock: &dyn Clock,
    ) -> Result<(Joined, Vec<HubDevice>)> {
        let code = JoinCode::parse(code)?;
        let to = Target {
            addresses: &code.addresses,
            fingerprint: code.fingerprint,
            hub: None,
        };
        let caller = Caller {
            identity,
            name: &self.own_name,
            join: Some(&code.token),
        };
        let line = dial(&to, &caller, clock, &mut Age::new(clock)).await?;
        let usable = usable(line.known.devices);
        let trusted = usable.iter().map(|listed| Trusted {
            device: listed.device,
            keys: listed.keys.clone(),
        });
        let joined = Joined {
            v: 1,
            hub: line.hub,
            hub_name: book::plain(&line.known.name),
            called: line.known.called.map(|name| book::plain(&name)),
            fingerprint: code.fingerprint,
            addresses: reachable(line.known.addresses),
            first: code.addresses,
            joined_ms: clock.wall_ms(),
            lines_sent: 0,
            awaits_first: usable.is_empty(),
            trusted: trusted.collect(),
            vouched: Vec::new(),
            gone: Vec::new(),
        };
        {
            let mut live = lock(&self.live);
            *live = Live {
                joined: Some(joined.clone()),
                listed: usable,
                online: false,
            };
            self.publish(&live);
        }
        self.keep().await?;
        self.changes.send_modify(|count| *count += 1);
        Ok((joined, self.devices()))
    }

    /// Forgets the hub. Blocks on the disk.
    pub(crate) fn leave(&self) -> Result<()> {
        {
            let mut live = lock(&self.live);
            if live.joined.is_none() {
                return Err(Error::NotFound("hub: this host is not joined to one"));
            }
            *live = Live::default();
            self.publish(&live);
        }
        let saved = self.save();
        self.changes.send_modify(|count| *count += 1);
        saved
    }

    /// Takes in what the hub says, before anything that follows it.
    pub(super) fn known(&self, known: Known) -> News {
        let mut live = lock(&self.live);
        let Live {
            joined: Some(joined),
            listed,
            online,
        } = &mut *live
        else {
            return News::default();
        };
        let before = joined.clone();
        *listed = usable(known.devices);
        *online = true;
        joined.hub_name = book::plain(&known.name);
        if let Some(called) = known.called {
            joined.called = Some(book::plain(&called));
        }
        let addresses = reachable(known.addresses);
        if !addresses.is_empty() {
            joined.addresses = addresses;
        }
        joined.trusted.retain(|trusted| {
            listed
                .iter()
                .any(|listed| listed.device == trusted.device && listed.keys == trusted.keys)
        });
        let first = listed.first().filter(|_| joined.awaits_first);
        let accepted = first.map(|first| Accepted {
            device: first.device,
            kind: first.kind,
        });
        if let Some(first) = first {
            joined.awaits_first = false;
            joined.accept(first);
        }
        joined.look_at_vouchers(listed);
        let changed = *joined != before;
        self.publish(&live);
        News { changed, accepted }
    }

    /// The link is down: nothing counts until the hub has said who is paired.
    pub(super) fn offline(&self) {
        let mut live = lock(&self.live);
        live.online = false;
        self.publish(&live);
    }

    fn publish(&self, live: &Live) {
        let called = live.joined.as_ref();
        let called = called.and_then(|joined| joined.called.as_ref());
        let name = called.unwrap_or(&self.own_name);
        self.name.send_if_modified(|current| {
            let changed = current != name;
            current.clone_from(name);
            changed
        });
        let mut roster = HashMap::new();
        if let (true, Some(joined)) = (live.online, &live.joined) {
            let counts = live.listed.iter().filter(|listed| joined.trusts(listed));
            roster.extend(counts.map(|listed| (listed.device, listed.keys.clone())));
        }
        self.roster.send_if_modified(|current| {
            let changed = **current != roster;
            if changed {
                *current = Arc::new(roster);
            }
            changed
        });
    }

    pub(crate) fn devices(&self) -> Vec<HubDevice> {
        let live = lock(&self.live);
        let Some(joined) = &live.joined else {
            return Vec::new();
        };
        let device = |listed: &Listed| HubDevice {
            device: listed.device,
            name: listed.name.clone(),
            kind: listed.kind,
            accepted: joined.trusts(listed),
        };
        live.listed.iter().map(device).collect()
    }

    /// The owner says on this host that a device of the hub is theirs. Blocks on
    /// the disk.
    pub(crate) fn accept(&self, device: &DeviceId) -> Result<Accepted> {
        let accepted = {
            let mut live = lock(&self.live);
            let Live {
                joined: Some(joined),
                listed,
                ..
            } = &mut *live
            else {
                return Err(Error::NotFound("hub: this host is not joined to one"));
            };
            let one = listed.iter().find(|listed| &listed.device == device);
            let one = one.ok_or(Error::NotFound("device"))?;
            joined.accept(one);
            let accepted = Accepted {
                device: one.device,
                kind: one.kind,
            };
            // Its watches count from now on, too. The hub says nothing new for
            // that, and may say nothing for weeks.
            joined.look_at_vouchers(listed);
            self.publish(&live);
            accepted
        };
        self.save().map(|()| accepted)
    }

    /// Notes how far the hub's copy of this host's record goes.
    pub(super) fn sent(&self, seq: u64) {
        if let Some(joined) = &mut lock(&self.live).joined {
            joined.lines_sent = joined.lines_sent.max(seq);
        }
    }

    /// [`Membership::save`] without blocking.
    pub(super) async fn keep(self: &Arc<Self>) -> Result<()> {
        let membership = Arc::clone(self);
        tokio::task::spawn_blocking(move || membership.save())
            .await
            .map_err(|_| Error::Stopped("a blocking task"))?
    }

    /// Blocks on the disk.
    fn save(&self) -> Result<()> {
        let _order = lock(&self.disk);
        match self.current() {
            Some(joined) => {
                let bytes =
                    serde_json::to_vec(&joined).map_err(|_| yebisu_bell_core::Error::Json)?;
                self.state.write_private(FILE, &bytes)
            }
            None => self.state.remove(FILE),
        }
    }
}

impl Joined {
    pub(super) fn addresses(&self) -> Vec<String> {
        let mut all = self.addresses.clone();
        all.extend(self.first.iter().cloned());
        let mut seen = Vec::new();
        all.retain(|address| {
            let new = !seen.contains(address);
            seen.push(address.clone());
            new
        });
        all
    }

    pub(super) fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    pub(super) fn lines_sent(&self) -> u64 {
        self.lines_sent
    }

    fn accept(&mut self, listed: &Listed) {
        self.awaits_first = false;
        if !self.trusts(listed) {
            self.trusted.push(Trusted {
                device: listed.device,
                keys: listed.keys.clone(),
            });
        }
    }

    fn trusts_itself(&self, listed: &Listed) -> bool {
        self.trusted
            .iter()
            .any(|trusted| trusted.device == listed.device && trusted.keys == listed.keys)
    }

    fn trusts(&self, listed: &Listed) -> bool {
        self.trusts_itself(listed)
            || listed
                .voucher
                .as_ref()
                .is_some_and(|voucher| self.vouched.contains(&voucher.nonce))
    }

    /// Finds the vouchers that count now. One that no longer does is gone.
    fn look_at_vouchers(&mut self, listed: &[Listed]) {
        let vouched = self.vouched(listed);
        for nonce in std::mem::replace(&mut self.vouched, vouched) {
            if !self.vouched.contains(&nonce) {
                self.gone.push(nonce);
            }
        }
        let many = self.gone.len().saturating_sub(MAX_GONE);
        self.gone.drain(..many);
    }

    /// The vouchers on the hub's list that a phone trusted here has signed.
    fn vouched(&self, all: &[Listed]) -> Vec<String> {
        let signed = |watch: &Listed| {
            let voucher = watch.voucher.as_ref()?;
            let phone = all
                .iter()
                .find(|phone| Some(phone.device) == watch.enrolled_by)?;
            let presence = phone.keys.presence.as_ref()?;
            let good = watch.kind == DeviceKind::Watch
                && watch.keys.presence.is_none()
                && self.trusts_itself(phone)
                && !self.gone.contains(&voucher.nonce)
                && voucher.holds(&self.hub, &phone.device, presence, &watch.keys.everyday);
            good.then(|| voucher.nonce.clone())
        };
        all.iter().filter_map(signed).collect()
    }
}

/// The devices of a list that makes sense: each once, with good keys, and no
/// voucher on two of them.
fn usable(listed: Vec<Listed>) -> Vec<Listed> {
    let mut good: Vec<Listed> = Vec::new();
    for mut one in listed {
        let nonce = |listed: &Listed| listed.voucher.as_ref().map(|voucher| voucher.nonce.clone());
        let twice = good.iter().any(|known| {
            known.device == one.device || nonce(known).is_some() && nonce(known) == nonce(&one)
        });
        if !twice && one.keys.check().is_ok() && good.len() < crate::devices::MAX_DEVICES {
            one.name = book::plain(&one.name);
            good.push(one);
        }
    }
    good
}

fn reachable(mut addresses: Vec<String>) -> Vec<String> {
    addresses.retain(|address| target(address).is_some());
    addresses.truncate(MAX_ADDRESSES);
    addresses
}

impl From<super::Why> for Refused {
    fn from(why: super::Why) -> Self {
        Self::Refused(why)
    }
}
