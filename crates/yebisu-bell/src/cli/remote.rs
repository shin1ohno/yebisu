//! Commands that ask the running program.

use super::{NOT_RUNNING, Out, control, local, print, removal, runtime};
use crate::{
    Error, Result,
    control::{Checked, Reply, Request},
    hooks_install,
    paths::StateDir,
    service,
};
use serde::Serialize;
use yebisu_bell_core::id::DeviceId;

pub(super) const ODD: Error =
    Error::Unsupported("the running yebisu-bell gave an unexpected answer");

/// Sends a request that has one reply.
fn ask(state: &StateDir, request: &Request) -> Result<Reply> {
    control(state, request)?.ok_or(NOT_RUNNING)?.reply()
}

pub(super) fn devices(state: &StateDir, out: &Out) -> Result<bool> {
    let reply = ask(state, &Request::Devices)?;
    let (devices, unfinished) = match &reply {
        Reply::Devices {
            devices,
            unfinished,
        } => (devices, unfinished),
        Reply::HubDevices { devices } => return super::link::hub_devices(devices, out),
        _ => return Err(ODD),
    };
    if !out.json(devices)? {
        out.text(&print::devices(devices))?;
        out.text(&removal::unfinished(unfinished))?;
    }
    Ok(true)
}

pub(super) fn revoke(state: &StateDir, wanted: &str, out: &Out) -> Result<bool> {
    let (devices, unfinished) = match ask(state, &Request::Devices)? {
        Reply::Devices {
            devices,
            unfinished,
        } => (devices, unfinished),
        Reply::HubDevices { .. } => {
            return Err(Error::Refused(
                "this host is a satellite; run this command on its hub",
            ));
        }
        _ => return Err(ODD),
    };
    let names = devices.iter().map(|known| (known.device, &*known.name));
    // A removal that the disk does not have can be tried once more.
    let again = unfinished.iter().map(|one| (one.device, &*one.name));
    let device = match find(names, wanted) {
        Err(Error::NotFound(_)) => find(again, wanted)?,
        found => found?,
    };
    let reply = ask(state, &Request::Revoke { device })?;
    let Reply::Revoked(revoked) = &reply else {
        return Err(ODD);
    };
    if !out.json(&reply)? {
        let kind = devices.iter().find(|known| known.device == device);
        let text = removal::revoked(revoked, kind.map(|known| known.kind));
        out.text(&text)?;
    }
    Ok(revoked.unfinished.is_none() && !revoked.busy && revoked.silent.is_empty())
}

/// The device with this identifier, or else the only one of this name. Revoking
/// the wrong one leaves the lost one in force, so nothing is guessed.
pub(super) fn find<'a>(
    devices: impl Iterator<Item = (DeviceId, &'a str)> + Clone,
    wanted: &str,
) -> Result<DeviceId> {
    if let Ok(device) = DeviceId::parse(&wanted.to_ascii_lowercase())
        && devices.clone().any(|(known, _)| known == device)
    {
        return Ok(device);
    }
    let mut named = devices.filter(|(_, name)| *name == wanted);
    match (named.next(), named.next()) {
        (Some((only, _)), None) => Ok(only),
        (None, _) => Err(Error::NotFound(
            "device; `yebisu-bell devices` lists identifiers and names",
        )),
        (Some(_), Some(_)) => Err(Error::Unsupported(
            "several devices have this name; use the identifier",
        )),
    }
}

pub(super) fn apns_check(state: &StateDir, out: &Out) -> Result<bool> {
    let checked = match control(state, &Request::ApnsCheck)? {
        Some(mut client) => match client.reply()? {
            Reply::Apns(checked) => checked,
            _ => return Err(ODD),
        },
        // Worth knowing before the first start, too.
        None => {
            let sender = local::sender(state)?;
            let now_s = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            let reply = runtime()?.block_on(sender.check(now_s))?;
            Checked::new(&sender, reply)
        }
    };
    if !out.json(&checked)? {
        out.text(&print::checked(&checked))?;
    }
    Ok(checked.accepted)
}

pub(super) fn ask_test(state: &StateDir, out: &Out) -> Result<bool> {
    let mut client = control(state, &Request::AskTest)?.ok_or(NOT_RUNNING)?;
    loop {
        let reply = client.reply()?;
        let json = out.json(&reply)?;
        match &reply {
            Reply::Asked { .. } if !json => out.text(
                "Asked. Answer on any device; neither answer does anything. Ctrl-C takes it back.\n",
            )?,
            Reply::Asked { .. } => {}
            Reply::TestOver(told) => {
                if !json {
                    out.text(&print::told(told))?;
                }
                return Ok(told.answered.is_some());
            }
            _ => return Err(ODD),
        }
    }
}

/// The status of a host where nothing runs.
#[derive(Serialize)]
struct Down {
    v: u8,
    running: bool,
}

/// What the running program says, and whether agents reach it: the hooks are
/// in files of the user who asks.
#[derive(Serialize)]
struct Whole {
    #[serde(flatten)]
    status: crate::serve::Status,
    /// `None` when Claude Code's settings cannot be read.
    hooks: Option<hooks_install::Status>,
}

pub(super) fn status(state: &StateDir, out: &Out) -> Result<bool> {
    let Some(mut client) = control(state, &Request::Status)? else {
        let down = Down {
            v: 1,
            running: false,
        };
        if !out.json(&down)? {
            out.text("yebisu-bell is not running here. Agents ask at their terminals only.\n")?;
        }
        return Ok(false);
    };
    let Reply::Status(status) = client.reply()? else {
        return Err(ODD);
    };
    let hooks = hooks_install::claude_directory()
        .and_then(|directory| {
            let program = service::program()?;
            hooks_install::Hooks::new(&directory, &program, state.path())?.status()
        })
        .ok();
    let whole = Whole {
        status: *status,
        hooks,
    };
    if !out.json(&whole)? {
        out.text(&print::status(&whole.status, whole.hooks.as_ref()))?;
    }
    Ok(whole.status.healthy())
}
