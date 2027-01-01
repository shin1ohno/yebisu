//! Which linked hosts have taken in the list of devices. An answer that has left
//! for one cannot be called back, so whoever removes a device is told the truth:
//! the removal is complete at a host when the host has confirmed it.

use super::book::Satellite;
use std::{collections::HashMap, time::Duration};
use tokio::{sync::watch, time::timeout};
use yebisu_bell_core::id::{DeviceId, HostId};

/// How long a removal waits for what had begun before it, here and at the other
/// hosts. A link that stands still is found dead only later.
pub(crate) const MOMENT: Duration = Duration::from_secs(5);

/// The lists that went over one connection.
#[derive(Clone, Debug, Default)]
struct Lists {
    /// The connection's number in the lane.
    over: u64,
    /// The last list that left, and who is on it.
    left: u64,
    devices: Vec<DeviceId>,
    confirmed: u64,
}

/// The hosts that are connected at the moment.
#[derive(Debug, Default)]
pub(super) struct Held(watch::Sender<HashMap<HostId, Lists>>);

/// Hosts that may still let a removed device answer, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Heard {
    /// They were connected and have not confirmed it in time.
    pub(crate) silent: Vec<String>,
    /// They were not connected. Nobody's answer counts there until they are, and
    /// then they hear of the removal first.
    pub(crate) away: Vec<String>,
}

impl Held {
    /// A new connection takes the place of an older one.
    pub(super) fn enter(&self, host: HostId, over: u64) -> Place<'_> {
        let lists = Lists {
            over,
            ..Lists::default()
        };
        self.0.send_modify(|all| {
            all.insert(host, lists);
        });
        Place {
            held: self,
            host,
            over,
        }
    }

    pub(super) async fn heard(&self, linked: Vec<Satellite>, gone: &[DeviceId]) -> Heard {
        let mut lists = self.0.subscribe();
        let there = lists.borrow_and_update().clone();
        let (there, away): (Vec<_>, Vec<_>) = linked
            .into_iter()
            .partition(|satellite| there.contains_key(&satellite.host));
        let is_silent = |all: &HashMap<HostId, Lists>, satellite: &Satellite| {
            // One that has just gone away may have got the last answer before.
            all.get(&satellite.host).is_none_or(|lists| {
                lists.left != lists.confirmed
                    || lists.devices.iter().any(|device| gone.contains(device))
            })
        };
        let all_heard = lists.wait_for(|all| !there.iter().any(|one| is_silent(all, one)));
        let _ = timeout(MOMENT, all_heard).await;
        let all = self.0.borrow();
        let silent = there.into_iter().filter(|one| is_silent(&all, one));
        Heard {
            silent: silent.map(|one| one.name).collect(),
            away: away.into_iter().map(|one| one.name).collect(),
        }
    }
}

/// One connection's lists. They go with it.
#[derive(Debug)]
pub(super) struct Place<'a> {
    held: &'a Held,
    host: HostId,
    over: u64,
}

impl Place<'_> {
    fn change(&self, change: impl FnOnce(&mut Lists)) {
        self.held.0.send_modify(|all| {
            let lists = all.get_mut(&self.host);
            if let Some(lists) = lists.filter(|lists| lists.over == self.over) {
                change(lists);
            }
        });
    }

    /// The number of a list that is about to leave.
    pub(super) fn leaves(&self, devices: Vec<DeviceId>) -> u64 {
        let mut number = 0;
        self.change(|lists| {
            lists.left += 1;
            lists.devices = devices;
            number = lists.left;
        });
        number
    }

    pub(super) fn confirmed(&self, number: u64) {
        self.change(|lists| lists.confirmed = number);
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.held.0.send_if_modified(|all| {
            let ours = all
                .get(&self.host)
                .is_some_and(|lists| lists.over == self.over);
            if ours {
                all.remove(&self.host);
            }
            ours
        });
    }
}
