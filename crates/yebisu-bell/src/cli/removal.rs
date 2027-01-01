//! What the commands say about removed devices. The owner has probably lost one,
//! so nothing here may promise more than is true.

use super::print::{first, line};
use crate::{
    control::Revoked,
    devices::{DeviceKind, Unfinished},
};
use std::fmt::Write as _;

/// After `revoke`. `kind` is missing when the removal was tried once more.
pub(super) fn revoked(revoked: &Revoked, kind: Option<DeviceKind>) -> String {
    let mut out = String::new();
    match &revoked.unfinished {
        None => line!(
            out,
            "Revoked. From now on it gets nothing new, and no new answer of it counts. What it \
             already received stays on it."
        ),
        Some(half) if half.lasts => line!(
            out,
            "Revoked, and a restart does not change that, but the disk does not have all of it: \
             {}. This program tries again every few seconds; `yebisu-bell status` tells.",
            half.why
        ),
        Some(half) => line!(
            out,
            "REVOKED UNTIL THE NEXT RESTART ONLY: {}. Make some room on the disk and run this \
             command again. This program also tries again every few seconds; until `yebisu-bell \
             status` no longer names the device, do not restart it.",
            half.why
        ),
    }
    if revoked.restarted {
        line!(
            out,
            "NOT OVER on this host: this program was started again less than ten minutes ago, and \
             does not know what of the device had begun before that. An answer or keys may still \
             reach an agent; look at the agents of this host."
        );
    } else if revoked.busy {
        line!(
            out,
            "NOT OVER on this host: an answer or keys of it had already begun to reach an agent \
             here, which has not said that they arrived. They may still do so; look at the agents \
             of this host."
        );
    }
    if !revoked.silent.is_empty() {
        line!(
            out,
            "NOT CONFIRMED by {}: an answer or keys that were already on their way there may still \
             take effect, or the program there was started again less than ten minutes ago and \
             cannot tell. Look at `yebisu-bell links` here and at `yebisu-bell status` there; once the \
             host is connected it has heard of this.",
            revoked.silent.join(", ")
        );
    }
    if !revoked.away.is_empty() {
        line!(
            out,
            "Not connected: {}. Only what had begun there before the connection ended can still take \
             effect. Until the host is connected again no device can do anything there, and then it \
             hears of this first.",
            revoked.away.join(", ")
        );
    }
    let watches = revoked.devices.len().saturating_sub(1);
    if watches > 0 {
        line!(
            out,
            "{watches} watch(es) that it had enrolled went with it."
        );
    }
    if kind == Some(DeviceKind::Watch) {
        line!(
            out,
            "iOS itself goes on showing the iPhone's notices on this watch, and a button pressed \
             there counts as the iPhone's. To end that, unpair the watch in Apple's Watch app, or \
             revoke the iPhone as well."
        );
    }
    out
}

/// Removals that the disk does not have yet.
pub(super) fn unfinished(all: &[Unfinished]) -> String {
    let mut out = String::new();
    for one in all {
        let until = if one.lasts {
            "the disk does not have all of it yet"
        } else {
            "UNTIL THE NEXT RESTART ONLY, because nothing of it could be written"
        };
        line!(
            out,
            "REVOKED        {} ({}): {until}. Make room on the disk; this program tries again \
             every few seconds",
            one.name,
            first(&one.device)
        );
    }
    out
}

/// Devices that this start did not believe `devices.json` about.
pub(super) fn left_out(names: &[String]) -> String {
    let mut out = String::new();
    for name in names {
        line!(
            out,
            "LEFT OUT       {name}: devices.json listed it at this start, although it had been \
             revoked. If that file came from a backup, look at the other devices as well"
        );
    }
    out
}
