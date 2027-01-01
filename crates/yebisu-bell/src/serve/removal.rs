//! Removing a device: its rights end at once, and then it is waited for what had
//! begun before, so that the owner hears what may still arrive, and where.

use super::Program;
use crate::{
    Result,
    control::{Halfway, Revoked},
    link::MOMENT,
};
use tokio::time::timeout;
use yebisu_bell_core::id::DeviceId;

impl Program {
    /// Ends every right of a device and of its watches.
    pub(crate) async fn revoke(&self, device: &DeviceId) -> Result<Revoked> {
        // Its watches go with it.
        let known = self.devices.list().into_iter();
        let mut gone: Vec<DeviceId> = known
            .filter(|one| one.enrolled_by == Some(*device))
            .map(|one| one.device)
            .collect();
        gone.push(*device);
        let (removal, heard, rests) = tokio::join!(
            self.server.revoke(device),
            self.door.heard(&gone),
            self.rests(&gone)
        );
        let removal = removal?;
        let unfinished = removal.unfinished.map(|why| {
            let open = self.devices.unfinished();
            let mut ours = open
                .iter()
                .filter(|one| removal.devices.contains(&one.device));
            let lasts = ours.all(|one| one.lasts);
            Halfway { lasts, why }
        });
        Ok(Revoked {
            devices: removal.devices,
            unfinished,
            busy: !rests,
            restarted: !rests && self.acts.is_unsure(),
            silent: heard.silent,
            away: heard.away,
        })
    }

    /// Whether everything ended in time that was being done at the agents of this
    /// host for devices that are `gone`, or are about to be.
    async fn rests(&self, gone: &[DeviceId]) -> bool {
        let mut roster = self.devices.roster();
        let rest = async {
            // Without the store nobody has a right any more.
            let _ = roster
                .wait_for(|left| gone.iter().all(|device| !left.contains_key(device)))
                .await;
            self.acts.rest(&self.devices.roster()).await;
        };
        timeout(MOMENT, rest).await.is_ok()
    }
}
