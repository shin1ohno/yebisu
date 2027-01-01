//! Devices that come to this host through the word of another one.
//!
//! The hub brings the signature and is not asked what it thinks of it. It counts
//! when it was made with the presence key of a device that this host trusts at
//! this moment, over exactly the keys that the hub lists now. Whoever came in
//! this way may vouch for others, as the owner would expect of a new phone.
//!
//! A signature has no date, so the hub could show it again after the device was
//! revoked. That is why this host remembers every device that it trusted once:
//! no signature brings one back, only the owner at this host.

use super::{Accepted, Joined, MAX_BARRED, MAX_GONE, Trusted};
use crate::link::wire::Listed;
use yebisu_bell_core::id::DeviceId;

impl Trusted {
    pub(super) fn is(&self, listed: &Listed) -> bool {
        self.device == listed.device && self.keys == listed.keys
    }
}

impl Joined {
    /// Drops who is not on the hub's list any more, or has other keys there.
    pub(super) fn drop_unlisted(&mut self, listed: &[Listed]) {
        let still = |trusted: &Trusted| {
            let listed = listed.iter().find(|listed| trusted.is(listed));
            listed.is_some_and(|listed| !self.bars(listed))
        };
        let trusted = self.trusted.clone();
        let (stay, go) = trusted.into_iter().partition(still);
        self.trusted = stay;
        self.forget(go);
    }

    /// Notes whom the hub's owner has removed. Only the word of the owner at this
    /// host lets one of them in again.
    pub(super) fn bar(&mut self, removed: Vec<DeviceId>) {
        for device in removed {
            if !self.barred.contains(&device) {
                self.barred.push(device);
            }
        }
        let many = self.barred.len().saturating_sub(MAX_BARRED);
        self.barred.drain(..many);
        self.forgot |= many > 0;
    }

    pub(super) fn bars(&self, listed: &Listed) -> bool {
        self.barred.contains(&listed.device)
    }

    /// Remembers who lost its right here.
    pub(super) fn forget(&mut self, gone: Vec<Trusted>) {
        self.revoked.extend(gone);
        self.note_full();
        // The oldest stay; see [`Joined::take_endorsed`].
        self.revoked.truncate(MAX_GONE);
    }

    /// Before anything is taken out of the list. An older version left no word
    /// of what it had dropped, so a full one counts as too small.
    pub(super) fn note_full(&mut self) {
        self.forgot |= self.revoked.len() >= MAX_GONE;
    }

    /// Takes in everybody whom a trusted device has vouched for.
    pub(super) fn take_endorsed(&mut self, all: &[Listed]) -> Vec<Accepted> {
        let mut new = Vec::new();
        self.note_full();
        if self.forgot {
            // Perhaps not all of them are remembered, so from here on only the
            // owner's word at this host lets anybody in.
            return new;
        }
        // Each trusted device is asked once about each other one, and those who
        // come in line up behind it.
        let mut next = 0;
        while let Some(by) = self.trusted.get(next).cloned() {
            next += 1;
            for listed in all {
                let mut signed = listed.endorsements.iter();
                let Some(signed) = signed.find(|signed| signed.by == by.device) else {
                    continue;
                };
                if !self.trusts_itself(listed)
                    && !self.bars(listed)
                    && !self.revoked.iter().any(|gone| gone.is(listed))
                    && signed.holds(
                        &self.hub,
                        &by.keys,
                        &listed.device,
                        &listed.keys,
                        &listed.seal,
                    )
                {
                    self.trusted.push(Trusted {
                        device: listed.device,
                        keys: listed.keys.clone(),
                        by: Some(by.device),
                    });
                    new.push(Accepted {
                        device: listed.device,
                        kind: listed.kind,
                        by: Some(by.device),
                    });
                }
            }
        }
        new
    }

    /// The device that vouched for this one, if it is here for that reason.
    pub(super) fn voucher_of(&self, listed: &Listed) -> Option<DeviceId> {
        let itself = self.trusted.iter().find(|trusted| trusted.is(listed));
        match itself {
            Some(trusted) => trusted.by,
            None => listed.enrolled_by.filter(|_| self.trusts(listed)),
        }
    }

    pub(super) fn trusts_device(&self, device: &DeviceId) -> bool {
        self.trusted.iter().any(|trusted| &trusted.device == device)
    }
}
