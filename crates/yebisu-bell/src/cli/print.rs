//! What the commands print for a person.

use crate::{
    control::Checked,
    hooks_install,
    serve::{DeviceStatus, PushKey, Reach, Status, Told},
    service::Outcome,
};
use std::{fmt::Write as _, path::Path};

const TRIAL: &str = "TRIAL RUN: the [trial] settings are active. Nothing reaches Apple, and the \
                     report does not count this run.\n";

/// Appends a line. Writing to a string cannot fail.
macro_rules! line {
    ($out:expr, $($text:tt)*) => { let _ = writeln!($out, $($text)*); };
}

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
    out.push_str(&devices(&status.devices));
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
        out.push_str("No device was told: none is paired.\n");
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
