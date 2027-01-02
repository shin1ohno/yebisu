//! What the commands print for a person.

use super::removal;
use crate::{
    control::Checked,
    hooks_install,
    link::{HubDevice, HubLink, Linked},
    serve::{DeviceStatus, PushKey, Reach, Status, Told},
    service::Outcome,
};
use std::{fmt::Write as _, path::Path};
use yebisu_bell_core::id::DeviceId;

const TRIAL: &str = "TRIAL RUN: the [trial] settings are active. Nothing reaches Apple, and the \
                     report does not count this run.\n";

/// Appends a line. Writing to a string cannot fail.
macro_rules! line {
    ($out:expr, $($text:tt)*) => {{ let _ = writeln!($out, $($text)*); }};
}
pub(super) use line;

pub(super) fn started(status: &Status) -> String {
    let mut out = String::new();
    line!(
        out,
        "yebisu-bell {} runs as {}",
        status.version,
        status.name
    );
    if let Some(address) = status.addresses.first() {
        line!(out, "devices reach it at {address}");
    }
    if status.trial {
        out.push_str(TRIAL);
    }
    push_key(&mut out, &status.push_key);
    without_effect(&mut out, &status.without_effect);
    if status.hub == Some(HubLink::NotJoined) {
        out.push_str(NOT_JOINED);
    }
    out
}

const NOT_JOINED: &str = "hub            NONE: run `yebisu-bell link new` on the hub and \
                          `yebisu-bell join -` here\n";

fn hub(out: &mut String, status: &Status) {
    let since = |ms: &u64| ago(status.now_ms, *ms);
    match &status.hub {
        None => {}
        Some(HubLink::NotJoined) => out.push_str(NOT_JOINED),
        Some(HubLink::Connected { hub, since_ms }) => {
            line!(out, "hub            {hub}, connected {}", since(since_ms));
        }
        Some(HubLink::Down { hub, since_ms, why }) => {
            line!(
                out,
                "hub            {hub}, NOT CONNECTED since {}: {why}. Agents ask at their \
                 terminals only",
                since(since_ms)
            );
        }
    }
}

pub(super) fn links(links: &[Linked]) -> String {
    let mut out = String::new();
    for link in links {
        let known = &link.satellite;
        let state = if link.out {
            "KEPT OUT for some minutes: it asked more questions than agents can. If nobody \
             there can explain that, run `yebisu-bell unlink` with its name"
        } else if link.connected {
            "connected"
        } else {
            "NOT CONNECTED: its questions reach no device"
        };
        line!(
            out,
            "linked host    {} ({}): {state}",
            known.name,
            known.host
        );
    }
    out
}

pub(super) fn hub_devices(devices: &[HubDevice]) -> String {
    let mut out = String::new();
    for device in devices {
        let accepted = match device.by {
            _ if !device.accepted => {
                "NOT ACCEPTED here; if it is yours and shows the same digits, vouch for it in the \
                 app of a device that is accepted, or run `yebisu-bell devices accept` with them"
                    .to_owned()
            }
            Some(by) if device.by_revoked => format!(
                "its answers count here, but LOOK AT IT: {}, which vouched for it, does not count \
                 any more. If it is yours, run `yebisu-bell devices accept` with its digits; if \
                 not, revoke it on the hub",
                first(&by)
            ),
            Some(by) => format!("its answers count here; {} vouched for it", first(&by)),
            None => "its answers count here".to_owned(),
        };
        let (id, name, kind) = (device.device, &device.name, device.kind.name());
        line!(out, "{id}  {name} ({kind}), {}: {accepted}", device.check);
    }
    out
}

pub(super) fn first(device: &DeviceId) -> String {
    device.to_string().chars().take(8).collect()
}

pub(super) fn accepted(device: &HubDevice) -> String {
    format!(
        "Accepted: {} ({}), {}. Its answers count on this host.\nIf it shows other digits, run \
         `yebisu-bell unlink` here now.\n",
        device.name,
        device.kind.name(),
        device.check
    )
}

pub(super) fn joined(hub: &str, devices: &[HubDevice], running: bool) -> String {
    let mut out = format!("Joined {hub}.\n");
    if devices.is_empty() {
        out.push_str(
            "No device is paired there yet. The first one will be accepted here by itself.\n",
        );
    } else {
        out.push_str("From now on these devices may answer for this host:\n");
        for device in devices {
            let (id, name, kind) = (first(&device.device), &device.name, device.kind.name());
            line!(out, "  {id}  {name} ({kind}), {}", device.check);
        }
        out.push_str(
            "If one of them is not yours, run `yebisu-bell unlink` now. One that is paired later \
             needs one\nof these to vouch for it in the app, or `yebisu-bell devices accept` here.\n",
        );
    }
    if !running {
        out.push_str(
            "Start the program with `yebisu-bell service install`, and let agents call it with \
             `yebisu-bell hooks install`.\n",
        );
    }
    out
}

fn without_effect(out: &mut String, keys: &[String]) {
    for key in keys {
        line!(
            out,
            "policy         {key} HAS NO EFFECT in this version; take it out of config.toml"
        );
    }
}

fn push_key(out: &mut String, key: &PushKey) {
    match key {
        PushKey::AtHub => {}
        PushKey::Missing => {
            line!(out, "push key       missing: a closed app hears nothing");
        }
        PushKey::Unusable { reason } => {
            line!(out, "push key       NOT USABLE: {reason}");
        }
        PushKey::Loaded { topic, environment } => {
            line!(out, "push key       loaded, for {topic} ({environment})");
        }
    }
}

fn ago(now_ms: u64, then_ms: u64) -> String {
    let seconds = now_ms.saturating_sub(then_ms) / 1_000;
    match seconds {
        0..120 => format!("{seconds} s ago"),
        120..7_200 => format!("{} min ago", seconds / 60),
        7_200..172_800 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} days ago", seconds / 86_400),
    }
}

pub(super) fn status(status: &Status, hooks: Option<&hooks_install::Status>) -> String {
    let mut out = String::new();
    if status.trial {
        out.push_str(TRIAL);
    }
    let since = ago(status.now_ms, status.started_ms);
    line!(out, "running        {}, started {since}", status.version);
    line!(out, "host           {} ({})", status.name, status.host);
    for address in &status.addresses {
        line!(out, "address        {address}");
    }
    push_key(&mut out, &status.push_key);
    if let Some(refused) = &status.push_refused {
        let reason = refused.reason.as_deref().unwrap_or("no reason given");
        let when = ago(status.now_ms, refused.at_ms);
        line!(out, "Apple          REFUSED a push {when}: {reason}");
    }
    let record = if status.record_failing {
        "CANNOT BE WRITTEN: no answer is handed to an agent"
    } else if status.disk_low {
        "written, but THE DISK IS FULL: only a small reserve is left"
    } else {
        "written"
    };
    line!(out, "record         {record}");
    without_effect(&mut out, &status.without_effect);
    line!(
        out,
        "Claude hooks   {}",
        match hooks {
            Some(hooks) if hooks.working() => "installed",
            Some(_) => "NOT COMPLETE; see `yebisu-bell hooks status`",
            None => "unknown: Claude Code's settings cannot be read",
        }
    );
    let agents = status.agents;
    line!(
        out,
        "agents         {} waiting, {} working, {} finished; {} open question(s)",
        agents.waiting,
        agents.working,
        agents.finished,
        status.open
    );
    if status.without_room > 0 {
        line!(
            out,
            "NOT SHOWN      {} question(s), because more than 256 were open; the terminals of \
             sessions that nobody needs any more can be closed",
            status.without_room
        );
    }
    for server in &status.unreadable {
        let since = ago(status.now_ms, server.since_ms);
        line!(
            out,
            "terminals      CANNOT READ the server \"{}\" since {since}: {}. Its agents and \
             terminals are not seen; this program may need an update",
            server.session,
            server.why
        );
    }
    out.push_str(&removal::unfinished(&status.unfinished));
    out.push_str(&removal::left_out(&status.left_out));
    hub(&mut out, status);
    out.push_str(&hub_devices(&status.unaccepted));
    out.push_str(&hub_devices(&status.to_check));
    if status.hub.is_none() {
        out.push_str(&links(&status.links));
        out.push_str(&devices(&status.devices));
    }
    out
}

pub(super) fn devices(devices: &[DeviceStatus]) -> String {
    let mut out = String::new();
    if devices.is_empty() {
        out.push_str("No device is paired. `yebisu-bell pair` pairs one.\n");
    }
    for device in devices {
        let push = match device.push {
            Reach::Ok => "gets notices",
            Reach::NoToken => "NO NOTICES: allow notifications and open the app once",
            Reach::TokenGone => "NO NOTICES: Apple calls its token dead; open the app once",
            Reach::WrongEnvironment => "NO NOTICES: Apple does not know its token; open the app",
            Reach::ViaPhone => "shows its iPhone's notices",
        };
        line!(
            out,
            "{}  {} ({}): {push}",
            device.device,
            device.name,
            device.kind.name()
        );
    }
    out
}

pub(super) fn checked(checked: &Checked) -> String {
    let reason = checked.reason.as_deref().unwrap_or("no reason given");
    if checked.accepted {
        format!(
            "Apple accepts the key and the team ({}). Whether {} is the right app shows with the \
             first notice: `yebisu-bell ask-test`.\n",
            checked.environment, checked.topic
        )
    } else {
        format!(
            "Apple did not accept it ({}, {}): {reason}\n",
            checked.environment, checked.topic
        )
    }
}

fn seconds(ms: i64) -> String {
    format!("{:.1} s", ms.max(0) as f64 / 1_000.0)
}

pub(super) fn told(told: &Told) -> String {
    let mut out = String::new();
    let span = |ms: u64| seconds(i64::try_from(ms).unwrap_or(i64::MAX));
    match &told.answered {
        Some(answered) => {
            let after = span(answered.after_ms);
            line!(out, "Answered \"{}\" after {after}.", answered.choice);
        }
        None => out.push_str("Nobody answered in time.\n"),
    }
    if told.devices.is_empty() {
        out.push_str(&match &told.hub {
            Some(hub) => format!("The devices were told by {hub}, which has the details.\n"),
            None => "No device was told: none is paired.\n".to_owned(),
        });
    }
    for device in &told.devices {
        let apple = match (device.apple, device.apple_after_ms) {
            (Some(yebisu_bell_core::record::PushStatus::Accepted), Some(after)) => {
                format!("Apple took it after {}", span(after))
            }
            (Some(_), _) => format!(
                "not sent ({})",
                device.reason.as_deref().unwrap_or("no reason given")
            ),
            (None, _) => "Apple has not answered".to_owned(),
        };
        let arrived = match device.arrived_after_ms {
            Some(after) => format!("arrived after {}", seconds(after)),
            None => "no word from the device yet that it arrived".to_owned(),
        };
        line!(out, "{}: {apple}; {arrived}", device.device);
    }
    out
}

pub(super) fn serviced(result: Outcome, file: &Path, advice: Option<&str>) -> String {
    let file = file.display();
    let mut out = match result {
        Outcome::Unchanged => format!("Already installed and running: {file}\n"),
        Outcome::Installed => format!("Installed and started: {file}\n"),
        Outcome::Removed => format!("Stopped and removed: {file}\n"),
        Outcome::Absent => "It was not installed.\n".to_owned(),
    };
    if let Some(advice) = advice {
        line!(out, "{advice}");
    }
    out
}
