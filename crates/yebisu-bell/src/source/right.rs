//! The right of a device to have something done at an agent of this host, and
//! what is being done for it at this moment. Both are needed for a removal: the
//! device loses the right at once, and whoever removes it waits for the rest.

use crate::origin::Roster;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until},
};
use yebisu_bell_core::{id::DeviceId, trust::DeviceKeys};

/// How long something counts as under way that began and whose end nobody
/// heard. A program that stood still may go on and do it after all.
const UNHEARD: Duration = Duration::from_secs(10 * 60);

/// The right of the device whose answer or input was accepted. It waits for the
/// disk, for its turn and for looks at the agent, and the owner may remove the
/// device meanwhile. They are then told that nothing of it counts any more, so
/// that must be true of what was accepted before, too.
#[derive(Clone, Debug)]
pub struct Right {
    roster: Roster,
    acts: Acts,
    device: DeviceId,
    keys: Box<DeviceKeys>,
}

impl Right {
    /// The right that `device` has now, if it has one.
    pub fn of(roster: &Roster, acts: &Acts, device: DeviceId) -> Option<Self> {
        let keys = roster.borrow().get(&device).cloned()?;
        Some(Self {
            roster: roster.clone(),
            acts: acts.clone(),
            device,
            keys: Box::new(keys),
        })
    }

    pub fn keys(&self) -> &DeviceKeys {
        &self.keys
    }

    /// Whether the device still has it, with the same keys.
    pub fn holds(&self) -> bool {
        self.roster.borrow().get(&self.device) == Some(&*self.keys)
    }

    /// Begins something that reaches the agent; `None` when the right is gone,
    /// and then it must not happen. It is noted before the look at the right, so
    /// a removal either is seen here or sees what was begun.
    pub fn act(&self) -> Option<Act> {
        let act = self.acts.begin(self.device);
        if self.holds() {
            return Some(act);
        }
        act.over();
        None
    }
}

/// What is under way at the agents of this host, by device.
#[derive(Clone, Debug, Default)]
pub struct Acts {
    all: Arc<watch::Sender<HashMap<DeviceId, UnderWay>>>,
    earlier: Option<Arc<Earlier>>,
}

/// What runs before this one may have begun. Nobody knows that any more, and no
/// clock says for certain how long ago it was.
#[derive(Debug)]
struct Earlier {
    /// Until when something may still come of it.
    until: Instant,
    /// The devices that had a right when this run began.
    devices: HashSet<DeviceId>,
    /// Whether there was such a run.
    ran: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct UnderWay {
    acts: usize,
    /// Until when one counts whose end nobody heard.
    unheard: Option<Instant>,
}

impl Acts {
    /// For a run that begins now with the devices of `roster`. `ran`: the record has
    /// lines of an earlier one.
    pub fn following(ran: bool, roster: &Roster) -> Self {
        let earlier = Earlier {
            until: Instant::now() + UNHEARD,
            devices: roster.borrow().keys().copied().collect(),
            ran,
        };
        Self {
            all: Arc::default(),
            earlier: Some(Arc::new(earlier)),
        }
    }

    /// Until when this run cannot say whether an earlier one had begun something for
    /// one of these devices. One that was paired since then had no part in that.
    fn unsure_of(&self, gone: &[DeviceId]) -> Option<Instant> {
        let earlier = self.earlier.as_ref()?;
        let known = gone.iter().any(|device| earlier.devices.contains(device));
        known.then_some(earlier.until)
    }

    pub(crate) fn is_unsure_of(&self, gone: &[DeviceId]) -> bool {
        self.unsure_of(gone)
            .is_some_and(|until| until > Instant::now())
    }

    fn begin(&self, device: DeviceId) -> Act {
        self.all
            .send_modify(|all| all.entry(device).or_default().acts += 1);
        Act {
            acts: self.clone(),
            device,
            heard: false,
        }
    }

    /// Returns once nothing is under way for a device that is not in `roster`.
    pub(crate) async fn rest(&self, roster: &Roster) {
        // Somebody may have left the list while this host was away.
        if let Some(earlier) = self.earlier.as_ref().filter(|earlier| earlier.ran) {
            sleep_until(earlier.until).await;
        }
        self.end_of(|device| !roster.borrow().contains_key(device))
            .await;
    }

    /// Returns once nothing is under way for these devices, which have no right any
    /// more.
    pub(crate) async fn rest_of(&self, gone: &[DeviceId]) {
        if let Some(until) = self.unsure_of(gone) {
            sleep_until(until).await;
        }
        self.end_of(|device| gone.contains(device)).await;
    }

    async fn end_of(&self, is_gone: impl Fn(&DeviceId) -> bool) {
        let mut all = self.all.subscribe();
        loop {
            let under_way = all.borrow_and_update().clone();
            let now = Instant::now();
            let gone = under_way
                .iter()
                .filter(|(device, _)| is_gone(device))
                .map(|(_, one)| *one);
            let (running, unheard): (Vec<_>, Vec<_>) = gone.partition(|one| one.acts > 0);
            let until = unheard.iter().filter_map(|one| one.unheard).max();
            let until = until.filter(|until| *until > now);
            if running.is_empty() && until.is_none() {
                return;
            }
            tokio::select! {
                // `self` keeps the sender.
                _ = all.changed() => {}
                () = sleep_until(until.unwrap_or(now + UNHEARD)) => {}
            }
        }
    }
}

/// Something that is being done at an agent for a device. Dropped without
/// [`Act::over`], it counts for a while longer.
#[derive(Debug)]
#[must_use]
pub struct Act {
    acts: Acts,
    device: DeviceId,
    heard: bool,
}

impl Act {
    /// It happened or it did not, and nothing of it is still to come.
    pub fn over(mut self) {
        self.heard = true;
    }
}

impl Drop for Act {
    fn drop(&mut self) {
        let now = Instant::now();
        self.acts.all.send_modify(|all| {
            if let Some(one) = all.get_mut(&self.device) {
                one.acts = one.acts.saturating_sub(1);
                if !self.heard {
                    one.unheard = Some(now + UNHEARD);
                }
            }
            // No device stays in the list for longer than something of it lasts.
            all.retain(|_, one| one.acts > 0 || one.unheard.is_some_and(|until| until > now));
        });
    }
}

#[cfg(test)]
#[path = "right_tests.rs"]
mod tests;
