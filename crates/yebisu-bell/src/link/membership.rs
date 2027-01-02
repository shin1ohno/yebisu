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
//! - was vouched for by such a device with its presence key; or
//! - is a watch that such a phone enrolled with its presence key;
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
    record::RecordHandle,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::watch;
use yebisu_bell_core::{
    endorse::digits,
    id::{DeviceId, HostId},
    record::Event,
    trust::DeviceKeys,
};

mod endorsed;

const FILE: &str = "link.json";
const MAX_FILE: usize = 256 * 1024;
/// Revoked devices that are remembered, and vouchers of revoked watches.
const MAX_GONE: usize = 256;
/// More than one list brings. The oldest go first.
const MAX_BARRED: usize = 1_024;
const MAX_ADDRESSES: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Trusted {
    device: DeviceId,
    keys: DeviceKeys,
    /// Who vouched for it. That device may be revoked by now; this one stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<DeviceId>,
}

/// A watch that counts for as long as its phone does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Vouched {
    /// Of the voucher.
    nonce: String,
    watch: Trusted,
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
    /// Those that were trusted once and that the hub took back.
    #[serde(default)]
    revoked: Vec<Trusted>,
    /// Somebody may be missing in `revoked` or `barred` because they were full.
    /// That stays so, also when there is room again.
    #[serde(default)]
    forgot: bool,
    /// The hub had no device when this host joined, so the first one it names is
    /// taken as the owner's. This happens once.
    awaits_first: bool,
    /// Devices that the hub calls removed, newest last, whether they ever counted
    /// here or not. The hub's list may come from a backup, and then only the
    /// hosts beside it know better.
    #[serde(default)]
    barred: Vec<DeviceId>,
    /// The vouchers that count now, and the nonces of those that never will again
    /// because their watches were revoked.
    #[serde(default)]
    watches: Vec<Vouched>,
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
    /// Sixteen digits made from its keys, which the device shows as well.
    pub check: String,
    /// The device that vouched for it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<DeviceId>,
    /// `by` does not count here any more. Whoever held it may have let this one
    /// in, so the owner should look at it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_revoked: bool,
}

/// A device whose answers count here from now on, for the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub(crate) device: DeviceId,
    pub(crate) kind: DeviceKind,
    pub(crate) by: Option<DeviceId>,
}

impl Accepted {
    /// Its line in this host's record.
    pub(crate) fn line(self) -> Event {
        Event::DevicePaired {
            device: self.device,
            kind: self.kind.name().to_owned(),
            by: self.by,
        }
    }
}

/// What came of a list of the hub.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[must_use]
pub(super) struct News {
    pub(super) accepted: Vec<Accepted>,
}

impl News {
    /// Writes down who is accepted. It holds already.
    pub(super) async fn write(&self, record: &RecordHandle) {
        for accepted in &self.accepted {
            let _ = record.append(accepted.line()).await;
        }
    }
}

#[derive(Default)]
struct Live {
    joined: Option<Joined>,
    /// The hub's last list.
    listed: Vec<Listed>,
    online: bool,
    /// Counts what the hub's lists changed, and how much of it is on disk.
    changed: u64,
    written: u64,
}

pub(crate) struct Membership {
    state: StateDir,
    live: Mutex<Live>,
    /// Held while writing, so the last writer writes the newest state.
    disk: Mutex<()>,
    roster: watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>,
    /// The hub's devices that are not in the roster for want of trust.
    refused: watch::Sender<Vec<DeviceId>>,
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
            refused: watch::Sender::default(),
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

    pub(super) fn refused(&self) -> watch::Receiver<Vec<DeviceId>> {
        self.refused.subscribe()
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
            by: None,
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
            revoked: Vec::new(),
            forgot: false,
            barred: Vec::new(),
            watches: Vec::new(),
            gone: Vec::new(),
        };
        {
            let mut live = lock(&self.live);
            *live = Live {
                joined: Some(joined.clone()),
                listed: usable,
                ..Live::default()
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
            changed,
            ..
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
        joined.bar(known.removed);
        joined.drop_unlisted(listed);
        let mut accepted = Vec::new();
        let first = listed.iter().find(|listed| !joined.bars(listed));
        if let Some(first) = first.filter(|_| joined.awaits_first) {
            joined.accept(first);
            accepted.push(Accepted {
                device: first.device,
                kind: first.kind,
                by: None,
            });
        }
        accepted.extend(joined.take_endorsed(listed));
        accepted.extend(joined.look_at_vouchers(listed));
        if *joined != before {
            *changed += 1;
        }
        self.publish(&live);
        News { accepted }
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
            let strange = live.listed.iter().filter(|listed| !joined.trusts(listed));
            let strange: Vec<_> = strange.map(|listed| listed.device).collect();
            self.refused.send_if_modified(|refused| {
                let changed = *refused != strange;
                *refused = strange;
                changed
            });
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
        let device = |listed: &Listed| {
            let by = joined.voucher_of(listed);
            HubDevice {
                device: listed.device,
                name: listed.name.clone(),
                kind: listed.kind,
                accepted: joined.trusts(listed),
                check: digits(&joined.hub, &listed.keys, &listed.seal),
                by,
                by_revoked: by.is_some_and(|by| !joined.trusts_device(&by)),
            }
        };
        live.listed.iter().map(device).collect()
    }

    /// The owner says on this host that a device of the hub is theirs. `check` has
    /// the digits they were shown: the hub may list other keys by now. Blocks on
    /// the disk. Returns everybody whom that lets in.
    pub(crate) fn accept(&self, device: &DeviceId, check: &str) -> Result<Vec<Accepted>> {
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
            if digits(&joined.hub, &one.keys, &one.seal) != check {
                return Err(Error::Refused("the hub has just changed this device"));
            }
            joined.accept(one);
            let mut accepted = vec![Accepted {
                device: one.device,
                kind: one.kind,
                by: None,
            }];
            // Whom it vouched for counts from now on, too, and so do its watches.
            // The hub says nothing new for that, and may say nothing for weeks.
            accepted.extend(joined.take_endorsed(listed));
            accepted.extend(joined.look_at_vouchers(listed));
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

    /// Writes what the hub's lists changed, if the disk does not have it yet.
    pub(super) async fn keep_up(self: &Arc<Self>) -> Result<()> {
        let behind = {
            let live = lock(&self.live);
            live.changed != live.written
        };
        if behind { self.keep().await } else { Ok(()) }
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
        let (joined, changed) = {
            let live = lock(&self.live);
            (live.joined.clone(), live.changed)
        };
        match joined {
            Some(joined) => {
                let bytes =
                    serde_json::to_vec(&joined).map_err(|_| yebisu_bell_core::Error::Json)?;
                self.state.write_private(FILE, &bytes)?;
            }
            None => self.state.remove(FILE)?,
        }
        let mut live = lock(&self.live);
        // Smaller after the host has joined another hub meanwhile.
        live.written = changed.min(live.changed);
        Ok(())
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
        self.barred.retain(|device| *device != listed.device);
        self.note_full();
        self.revoked.retain(|gone| !gone.is(listed));
        // From now on it is the owner's own word, whoever vouched before.
        self.trusted.retain(|trusted| !trusted.is(listed));
        self.trusted.push(Trusted {
            device: listed.device,
            keys: listed.keys.clone(),
            by: None,
        });
    }

    fn trusts_itself(&self, listed: &Listed) -> bool {
        self.trusted.iter().any(|trusted| trusted.is(listed))
    }

    fn trusts(&self, listed: &Listed) -> bool {
        self.trusts_itself(listed)
            || !self.bars(listed)
                && listed.voucher.as_ref().is_some_and(|voucher| {
                    self.watches.iter().any(|one| one.nonce == voucher.nonce)
                })
    }

    /// Finds the watches whose vouchers count now, and returns those that are new.
    /// A voucher that no longer does is gone for good, and its watch is one that
    /// lost its right, unless another voucher has brought it back.
    fn look_at_vouchers(&mut self, listed: &[Listed]) -> Vec<Accepted> {
        let vouched = self.vouched(listed);
        let before = std::mem::replace(&mut self.watches, vouched);
        for old in &before {
            if self.watches.contains(old) {
                continue;
            }
            self.gone.push(old.nonce.clone());
            let is_back = |one: &Vouched| one.watch.device == old.watch.device;
            if !self.watches.iter().any(is_back) {
                self.forget(vec![old.watch.clone()]);
            }
        }
        let many = self.gone.len().saturating_sub(MAX_GONE);
        self.gone.drain(..many);
        let new = self.watches.iter().filter(|one| !before.contains(one));
        new.map(|one| Accepted {
            device: one.watch.device,
            kind: DeviceKind::Watch,
            by: one.watch.by,
        })
        .collect()
    }

    /// The vouchers on the hub's list that a phone trusted here has signed.
    fn vouched(&self, all: &[Listed]) -> Vec<Vouched> {
        let signed = |watch: &Listed| {
            let voucher = watch.voucher.as_ref()?;
            let phone = all
                .iter()
                .find(|phone| Some(phone.device) == watch.enrolled_by)?;
            let presence = phone.keys.presence.as_ref()?;
            let good = watch.kind == DeviceKind::Watch
                && watch.keys.presence.is_none()
                && self.trusts_itself(phone)
                && !self.bars(watch)
                && !self.gone.contains(&voucher.nonce)
                && voucher.holds(&self.hub, &phone.device, presence, &watch.keys.everyday);
            good.then(|| Vouched {
                nonce: voucher.nonce.clone(),
                watch: Trusted {
                    device: watch.device,
                    keys: watch.keys.clone(),
                    by: Some(phone.device),
                },
            })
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
            one.endorsements.truncate(crate::devices::MAX_DEVICES);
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
