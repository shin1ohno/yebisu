//! Which devices the linked hosts do not know yet, as they say themselves. It is
//! for the owner's eyes only: no right follows from it.

use super::{Hub, fleet::Fleet, lock};
use yebisu_bell_core::id::{DeviceId, HostId};

/// One linked host and the devices whose answers it refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusing {
    /// As the host calls itself.
    pub(crate) name: String,
    pub(crate) devices: Vec<DeviceId>,
}

impl Hub {
    /// Notes what `host` said last. It holds while the host is away, too: a
    /// signature that is collected meanwhile is there when it comes back.
    pub(crate) fn refuses(&self, host: &HostId, devices: Vec<DeviceId>) {
        lock(&self.0.fleet).refuses(host, devices);
    }

    pub(crate) fn refusing(&self) -> Vec<Refusing> {
        lock(&self.0.fleet).refusing()
    }
}

impl Fleet {
    fn refuses(&mut self, host: &HostId, devices: Vec<DeviceId>) {
        if let Some(member) = self.members.iter_mut().find(|member| &member.host == host) {
            member.refuses = devices;
        }
    }

    fn refusing(&self) -> Vec<Refusing> {
        let named = self.members.iter().filter(|one| !one.refuses.is_empty());
        let named = named.filter_map(|member| {
            Some(Refusing {
                name: member.view.as_ref()?.name.clone(),
                devices: member.refuses.clone(),
            })
        });
        named.collect()
    }
}
