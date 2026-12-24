//! The devices as the hub's record knows them: when each was paired, and what
//! it said about its clock.

use super::{
    clock::{At, Claim},
    index::{NOT_SENT, Push},
    input::Record,
};
use crate::{
    id::{DeviceId, PushId},
    record::{Event, PushPurpose},
};
use std::collections::{BTreeMap, HashMap};

/// One paired device, as the hub's record knows it.
#[derive(Clone, Debug)]
pub(super) struct Device {
    pub kind: String,
    /// From how many lines of the hub's record on it was paired, and the line
    /// that ended that.
    pub paired: Vec<(usize, Option<usize>)>,
    /// Its pairing line is not in the record.
    pub assumed: bool,
    /// At least one question was pushed to it.
    pub pushed: bool,
    /// The latest moment on the hub's clock it sent a receipt about.
    pub heard_ms: i64,
    /// Offsets it reported, in the order of the lines, for presses that have no
    /// receipt of their own.
    pub offsets: Vec<(At, Claim)>,
}

impl Device {
    /// The pairing that held when the hub's record had `lines` lines: `None`
    /// if there was none, else the line that ended it later.
    pub fn pairing(&self, lines: usize) -> Option<Option<usize>> {
        self.paired
            .iter()
            .find(|(from, to)| *from <= lines && to.is_none_or(|to| lines <= to))
            .map(|(_, to)| *to)
    }

    /// A watch shows the notices of its iPhone. Unless the hub pushes to it
    /// directly, it has nothing of its own to receive.
    pub fn has_notices(&self) -> bool {
        self.kind != "watch" || self.pushed
    }

    /// What the device's clock said at `device_ms`, with the offset measured
    /// closest to `at`, a line of the hub.
    pub fn claim_near(&self, at: &At, device_ms: u64) -> Option<Claim> {
        let next = self
            .offsets
            .partition_point(|(when, _)| when.position < at.position);
        self.offsets[next.saturating_sub(1)..]
            .iter()
            .take(2)
            .map(|(when, claim)| ((when.wall - at.wall).abs(), claim))
            .min_by_key(|(apart, claim)| (*apart, claim.error_ms))
            .map(|(apart, claim)| claim.moved(device_ms, apart))
    }
}

/// Reads the devices from the record of the hub, which is record number `hub`.
pub(super) fn devices(
    record: &Record,
    hub: usize,
    pushes: &HashMap<PushId, Push<'_>>,
) -> BTreeMap<DeviceId, Device> {
    let mut devices: BTreeMap<DeviceId, Device> = BTreeMap::new();
    // A pairing line that is not there was lost with the first lines lost,
    // so that a device gets too many rows rather than too few.
    let lost = record.first_loss();
    for (position, line) in record.lines.iter().enumerate() {
        let at = At::new(hub, position, line);
        let device = match &line.event {
            Event::DevicePaired { device, .. }
            | Event::DeviceRevoked { device }
            | Event::PushSent { device, .. } => *device,
            Event::Receipt { push, device, .. }
                if pushes.get(push).is_none_or(|sent| sent.device == *device) =>
            {
                *device
            }
            _ => continue,
        };
        let known = devices.contains_key(&device);
        let held = devices.entry(device).or_insert_with(|| Device {
            kind: "unknown".to_owned(),
            paired: Vec::new(),
            assumed: false,
            pushed: false,
            heard_ms: i64::MIN,
            offsets: Vec::new(),
        });
        if !known && !matches!(line.event, Event::DevicePaired { .. }) {
            held.assumed = true;
            let from = lost.filter(|lost| *lost <= position).unwrap_or(0);
            held.paired.push((from, None));
        }
        match &line.event {
            Event::DevicePaired { kind, .. } => {
                held.kind.clone_from(kind);
                if held.paired.last().is_none_or(|(_, to)| to.is_some()) {
                    held.paired.push((position + 1, None));
                }
            }
            Event::DeviceRevoked { .. } => {
                if let Some((_, to @ None)) = held.paired.last_mut() {
                    *to = Some(position);
                }
            }
            Event::PushSent {
                purpose, attempt, ..
            } => {
                held.pushed |= *purpose == PushPurpose::Ask && *attempt != NOT_SENT;
            }
            Event::Receipt {
                device_ms,
                offset_ms,
                error_ms,
                ..
            } => {
                let claim = Claim::new(*device_ms, *offset_ms, *error_ms);
                held.heard_ms = held.heard_ms.max(claim.host_ms().min(at.wall));
                held.offsets.push((at, claim));
            }
            _ => {}
        }
    }
    devices
}
