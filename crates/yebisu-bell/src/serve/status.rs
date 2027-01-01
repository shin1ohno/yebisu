//! What the running program says about itself. Nothing in here is a secret or a
//! question's text, so it may be pasted into a bug report.

use super::{Program, Reach, Refused};
use crate::{
    apns::{Host, Sender},
    config::Config,
    devices::{DeviceKind, Unfinished},
    herdr::directory::{Directory, Unreadable},
    link::{HubDevice, HubLink, Linked},
    origin::task::millis,
    record::Disk,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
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
    /// This is a satellite; its hub has the key.
    AtHub,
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
    /// Only the room that was kept for this moment is left.
    #[serde(default)]
    pub disk_low: bool,
    /// Terminal servers that answer and cannot be understood: what their agents
    /// do is not known, and their terminals do not open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<UnreadableServer>,
    /// Questions of this run that no device shows because too many were open.
    #[serde(default)]
    pub without_room: u64,
    pub push_key: PushKey,
    /// Apple's last refusal of the pushes themselves in this run, until it takes
    /// one again.
    pub push_refused: Option<Refused>,
    pub devices: Vec<DeviceStatus>,
    /// Removed devices that the disk still has: work that is not finished.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unfinished: Vec<Unfinished>,
    /// Names of devices that `devices.json` listed at this start although they
    /// had been removed. They were left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// Open questions on all hosts.
    pub open: usize,
    pub agents: Counts,
    /// On a hub: the hosts that joined it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Linked>,
    /// On a satellite: how it stands with its hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<HubLink>,
    /// On a satellite: devices of the hub whose answers do not count here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unaccepted: Vec<HubDevice>,
    /// On a satellite: devices that count here by the word of one that does not
    /// count any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_check: Vec<HubDevice>,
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
        // Not in the expression below, where the borrow would last to its end.
        let addresses = self.server.addresses().borrow().to_vec();
        Status {
            v: 1,
            running: true,
            version: self.config.version(),
            name: self.config.name.clone(),
            host: self.hub.host(),
            trial: self.config.trial.is_some(),
            started_ms: self.started_ms,
            now_ms: self.clock.wall_ms(),
            addresses,
            without_effect: without_effect(&self.config),
            record_failing: self.record.failing(),
            disk_low: self.record.disk() == Disk::Low,
            unreadable: unreadable(&self.terminals, self.clock.wall_ms()),
            without_room: self.signs.without_room(),
            push_key: self.key.clone(),
            push_refused: self.health.refused(&self.devices.list()),
            devices: self.listed(),
            unfinished: self.devices.unfinished(),
            left_out: self.devices.left_out().to_vec(),
            open: state.cards.len(),
            agents: counts.fold(Counts::default(), Counts::plus),
            links: self.linked(),
            hub: None,
            unaccepted: Vec::new(),
            to_check: Vec::new(),
        }
    }

    /// The hosts that joined this hub, by name.
    pub(crate) fn linked(&self) -> Vec<Linked> {
        let state = self.hub.state().borrow().clone();
        let connected = |host| {
            let mut hosts = state.hosts.iter();
            hosts.any(|known| known.host == host && known.reachable)
        };
        let mut links: Vec<Linked> = self
            .book
            .list()
            .into_iter()
            .map(|satellite| Linked {
                connected: connected(satellite.host),
                out: self.hub.is_out(&satellite.host),
                satellite,
            })
            .collect();
        links.sort_by(|a, b| a.satellite.name.cmp(&b.satellite.name));
        links
    }
}

/// One terminal server that cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreadableServer {
    /// Its session's name.
    pub session: String,
    pub since_ms: u64,
    pub why: String,
}

/// Those that have been like that for longer than an update takes.
pub(super) fn unreadable(terminals: &Directory, now_ms: u64) -> Vec<UnreadableServer> {
    let all = terminals.unreadable();
    let all = all.borrow();
    let lasting = all
        .values()
        .filter(|server| server.since.elapsed() >= UPDATE);
    let shown = |server: &Unreadable| UnreadableServer {
        session: server.session.clone(),
        since_ms: now_ms.saturating_sub(millis(server.since.elapsed())),
        why: server.why.clone(),
    };
    lasting.map(shown).collect()
}

const UPDATE: Duration = Duration::from_secs(5);

/// The keys of the policy that this version reads and does not follow.
pub(super) fn without_effect(config: &Config) -> Vec<String> {
    let keys = config.policy.without_effect().into_iter();
    keys.map(str::to_owned).collect()
}

impl Status {
    /// Whether every question reaches a closed app, and answers their agents, and
    /// nobody else has a right to them.
    pub fn healthy(&self) -> bool {
        let reaches = match &self.hub {
            Some(hub) => matches!(hub, HubLink::Connected { .. }),
            None => matches!(self.push_key, PushKey::Loaded { .. }),
        };
        let clean = self.unreadable.is_empty() && self.unfinished.is_empty();
        !self.record_failing && clean && reaches
    }
}
