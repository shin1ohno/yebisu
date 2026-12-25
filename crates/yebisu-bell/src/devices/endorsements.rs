//! How paired devices vouch for one another, for the hosts that do not take this
//! hub's word (docs/bell-link.md, "Devices"). The hub checks a signature only to
//! tell a mistake at once; the linked hosts check it for themselves.

use super::{Device, Devices, lock};
use crate::{Error, Result, auth};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use yebisu_bell_core::{
    endorse::verify_endorsement,
    id::{DeviceId, HostId},
    trust::{DeviceKeys, Level, PublicKey},
};

/// A known device's signature over the keys of another one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endorsement {
    /// Who signed.
    pub by: DeviceId,
    /// Of its presence key, base64url.
    pub signature: String,
}

impl Endorsement {
    /// Whether the device with the keys `by` signed exactly this device at `hub`
    /// with its presence key. The everyday key does not do: it signs without
    /// anybody being asked.
    pub(crate) fn holds(
        &self,
        hub: &HostId,
        by: &DeviceKeys,
        device: &DeviceId,
        keys: &DeviceKeys,
        seal: &PublicKey,
    ) -> bool {
        by.key(Level::Presence).is_some_and(|presence| {
            verify_endorsement(presence, &self.signature, hub, device, keys, seal).is_ok()
        })
    }
}

impl Device {
    /// Whether `by` has vouched for this device with the keys both have now.
    pub(crate) fn is_endorsed(&self, hub: &HostId, by: &Self) -> bool {
        let theirs = self.endorsements.iter().find(|one| one.by == by.device);
        theirs.is_some_and(|one| one.holds(hub, &by.keys, &self.device, &self.keys, &self.seal))
    }
}

impl Devices {
    /// Keeps the signature with which `by` vouches for `device`; call
    /// [`Devices::save`] next.
    pub(crate) fn endorse(
        &self,
        hub: &HostId,
        by: &DeviceId,
        device: &DeviceId,
        signature: String,
    ) -> Result<()> {
        let mut live = lock(&self.live);
        let known = |wanted: &DeviceId| live.devices.iter().find(|one| &one.device == wanted);
        let signer = known(by).ok_or(Error::NotFound("device"))?;
        if signer.keys.key(Level::Presence).is_none() {
            return Err(auth::Error::NeedsPresence.into());
        }
        if by == device {
            return Err(Error::Refused("a device cannot vouch for itself"));
        }
        let mut new = known(device)
            .ok_or(Error::NotFound("device to vouch for"))?
            .clone();
        new.endorsements.retain(|one| &one.by != by);
        new.endorsements.push(Endorsement { by: *by, signature });
        if !new.is_endorsed(hub, signer) {
            return Err(auth::Error::Unauthorized.into());
        }
        if let Some(known) = live.devices.iter_mut().find(|one| &one.device == device) {
            known.endorsements = new.endorsements;
        }
        self.news.send_modify(|count| *count += 1);
        Ok(())
    }

    /// Changes when linked hosts have to hear more of a device than the roster
    /// says: that it was vouched for, or paired again.
    pub(crate) fn news(&self) -> watch::Receiver<u64> {
        self.news.subscribe()
    }
}
