//! What the running program says about itself. Nothing in here is a secret or a
//! question's text, so it may be pasted into a bug report.

use super::{Program, Reach, Refused};
use crate::{
    apns::{Host, Sender},
    devices::DeviceKind,
};
use serde::{Deserialize, Serialize};
use yebisu_bell_core::{
    fleet::Counts,
    id::{DeviceId, HostId},
};

/// Whether this hub can push.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum PushKey {
    /// There is no `apns/config.json`: only an opened app shows questions.
    Missing,
    /// The reason names the file or the field, never its content.
    Unusable { reason: String },
    Loaded {
        /// The app the pushes are for.
        topic: String,
        /// `production` or `sandbox`: where the key's settings point.
        environment: String,
    },
}

impl PushKey {
    pub(super) fn of(sender: &Sender) -> Self {
        Self::Loaded {
            topic: sender.topic().to_owned(),
            environment: match sender.environment() {
                Host::Production => "production".to_owned(),
                Host::Sandbox => "sandbox".to_owned(),
            },
        }
    }
}

/// One paired device, for a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceStatus {
    pub device: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub paired_ms: u64,
    pub last_contact_ms: Option<u64>,
    /// Whether Apple can reach it.
    pub push: Reach,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub v: u8,
    pub running: bool,
    pub version: String,
    pub name: String,
    pub host: HostId,
    /// The test runner's settings are active: this is no real use.
    pub trial: bool,
    pub started_ms: u64,
    pub now_ms: u64,
    /// Where devices reach this hub, best first.
    pub addresses: Vec<String>,
    /// Keys of `[policy]` that are set and do nothing in this version.
    #[serde(default)]
    pub without_effect: Vec<String>,
    /// The record cannot be written. No answer is handed to an agent then.
    pub record_failing: bool,
    pub push_key: PushKey,
    /// Apple's last refusal of the pushes themselves in this run.
    pub push_refused: Option<Refused>,
    pub devices: Vec<DeviceStatus>,
    /// Open questions on all hosts.
    pub open: usize,
    pub agents: Counts,
}

impl Program {
    pub(crate) fn listed(&self) -> Vec<DeviceStatus> {
        let mut devices: Vec<_> = self
            .devices
            .list()
            .into_iter()
            .map(|device| DeviceStatus {
                push: self.health.reach(&device),
                device: device.device,
                name: device.name,
                kind: device.kind,
                paired_ms: device.paired_ms,
                last_contact_ms: device.last_contact_ms,
            })
            .collect();
        devices.sort_by_key(|device| (device.paired_ms, device.device));
        devices
    }

    pub(crate) fn status(&self) -> Status {
        let state = self.hub.state().borrow().clone();
        let counts = state.hosts.iter().map(|host| Counts::of(&host.agents));
        Status {
            v: 1,
            running: true,
            version: self.config.version(),
            name: self.config.name.clone(),
            host: self.hub.host(),
            trial: self.config.trial.is_some(),
            started_ms: self.started_ms,
            now_ms: self.clock.wall_ms(),
            addresses: self.server.addresses().borrow().to_vec(),
            without_effect: self
                .config
                .policy
                .without_effect()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            record_failing: self.record.failing(),
            push_key: self.key.clone(),
            push_refused: self.health.refused(),
            devices: self.listed(),
            open: state.cards.len(),
            agents: counts.fold(Counts::default(), Counts::plus),
        }
    }
}

impl Status {
    /// Whether questions reach a closed app and answers their agents.
    pub fn healthy(&self) -> bool {
        !self.record_failing && matches!(self.push_key, PushKey::Loaded { .. })
    }
}
