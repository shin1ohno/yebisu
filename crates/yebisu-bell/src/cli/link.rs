//! Commands about other hosts: on the hub `link new`, `links` and `unlink HOST`;
//! on a satellite `join CODE`, `devices accept DEVICE` and `unlink`.

use super::{NOT_RUNNING, Out, config, control, print, remote::ODD, runtime};
use crate::{
    Error, Result,
    clock::SystemClock,
    config::{Identity, Role},
    control::{Reply, Request},
    devices::Devices,
    link::{HubDevice, Linked, Membership},
    paths::StateDir,
};
use std::{
    io::{self, BufRead, IsTerminal as _, Write as _},
    sync::Arc,
};
use yebisu_bell_core::id::{DeviceId, HostId};

const CONFIG: &str = "config.toml";
/// Bytes read in search of a join code, which is much shorter.
const MAX_TYPED: u64 = 4_096;
const MAY_MOVE: &str = "\
This hub has only addresses of the local network. When its router gives it another one while
the other host is away, that host may not find it again. Give it a fixed address there, or use
Tailscale; see \"Another host\" in docs/bell.md.

";
const SATELLITE: &[u8] = b"role = \"satellite\"\n";

fn ask(state: &StateDir, request: &Request) -> Result<Reply> {
    control(state, request)?.ok_or(NOT_RUNNING)?.reply()
}

/// Shows a code and waits for the host that uses it.
pub(super) fn new(state: &StateDir, out: &Out) -> Result<bool> {
    let mut client = control(state, &Request::LinkNew)?.ok_or(NOT_RUNNING)?;
    loop {
        let reply = client.reply()?;
        let json = out.json(&reply)?;
        match &reply {
            Reply::JoinCode {
                code,
                lifetime_ms,
                only_local,
            } if !json => out.text(&format!(
                "Run `yebisu-bell join -` on the other host within {} minutes and give it this \
                 code, which works once:\n\n  \
                 {code}\n\n{}Waiting for it; Ctrl-C makes the code void.\n",
                lifetime_ms / 60_000,
                if *only_local { MAY_MOVE } else { "" }
            ))?,
            Reply::JoinCode { .. } => {}
            Reply::Linked { host, name } => {
                if !json {
                    out.text(&format!("{name} has joined. Its identifier is {host}\n"))?;
                }
                return Ok(true);
            }
            _ => return Err(ODD),
        }
    }
}

fn linked(state: &StateDir) -> Result<Vec<Linked>> {
    match ask(state, &Request::Links)? {
        Reply::Links { links } => Ok(links),
        _ => Err(ODD),
    }
}

pub(super) fn list(state: &StateDir, out: &Out) -> Result<bool> {
    let links = linked(state)?;
    if !out.json(&links)? {
        out.text(&match links.as_slice() {
            [] => "No other host has joined. `yebisu-bell link new` lets one in.\n".to_owned(),
            links => print::links(links),
        })?;
    }
    Ok(true)
}

/// What is left to do on the hosts that joined before a device was paired.
pub(super) fn not_accepting(state: &StateDir) -> Result<String> {
    let names: Vec<String> = linked(state)?
        .into_iter()
        .map(|link| link.satellite.name)
        .collect();
    Ok(if names.is_empty() {
        String::new()
    } else {
        format!(
            "The hosts that joined before do not accept its answers yet: {}\nVouch for it in the \
             app of a device that they know, or run `yebisu-bell devices accept` there with the \
             16 digits that the new device shows.\n",
            names.join(", ")
        )
    })
}

/// With a name or an identifier: takes that host out of this hub. Without:
/// takes this satellite out of its hub.
pub(super) fn unlink(state: &StateDir, wanted: Option<&str>, out: &Out) -> Result<bool> {
    let request = match wanted {
        Some(wanted) => Request::Unlink {
            host: find(&linked(state)?, wanted)?,
        },
        None => Request::Leave,
    };
    let reply = match control(state, &request)? {
        Some(mut client) => client.reply()?,
        None if wanted.is_none() => {
            let name = config(state)?.name;
            Membership::load(state, &name)?.leave()?;
            Reply::Unlinked {}
        }
        None => return Err(NOT_RUNNING),
    };
    if !matches!(reply, Reply::Unlinked {}) {
        return Err(ODD);
    }
    if !out.json(&reply)? {
        out.text(match wanted {
            Some(_) => "Unlinked. It can no longer connect, and its questions are gone here.\n",
            None => {
                "This host has no hub any more. Run `yebisu-bell unlink` with its name on the \
                 hub too.\n"
            }
        })?;
    }
    Ok(true)
}

/// The host with this identifier, or else the only one of this name.
fn find(links: &[Linked], wanted: &str) -> Result<HostId> {
    let mut hosts = links.iter().map(|link| &link.satellite);
    if let Ok(host) = HostId::parse(&wanted.to_ascii_lowercase())
        && hosts.clone().any(|known| known.host == host)
    {
        return Ok(host);
    }
    let named = hosts.by_ref().filter(|known| known.name == wanted);
    match named.map(|known| known.host).collect::<Vec<_>>().as_slice() {
        [only] => Ok(*only),
        [] => Err(Error::NotFound(
            "linked host; `yebisu-bell links` lists identifiers and names",
        )),
        _ => Err(Error::Unsupported(
            "several hosts have this name; use the identifier",
        )),
    }
}

/// The first line of `input`. A code in the arguments of a program can be read by
/// every user of the host, and whoever is faster joins with it.
fn typed(input: impl BufRead) -> Result<String> {
    let mut code = String::new();
    let failed = |_| Error::Stopped("the input");
    input.take(MAX_TYPED).read_line(&mut code).map_err(failed)?;
    Ok(code.trim().to_owned())
}

pub(super) fn join(state: &StateDir, code: Option<String>, out: &Out) -> Result<bool> {
    let code = match code {
        Some(code) => code,
        None => {
            let input = io::stdin();
            if input.is_terminal() {
                let mut hint = io::stderr();
                let _ = hint.write_all(b"Paste the code and press Enter: ");
            }
            typed(input.lock())?
        }
    };
    let request = Request::Join { code: code.clone() };
    let (reply, running) = match control(state, &request)? {
        Some(mut client) => (client.reply()?, true),
        None => (join_here(state, &code)?, false),
    };
    let Reply::Joined { hub, devices } = &reply else {
        return Err(ODD);
    };
    if !out.json(&reply)? {
        out.text(&print::joined(hub, devices, running))?;
    }
    Ok(true)
}

/// Joins while nothing runs, and makes this host a satellite when nobody has
/// said yet what it is.
fn join_here(state: &StateDir, code: &str) -> Result<Reply> {
    let config = config(state)?;
    let undecided = state.read(CONFIG, usize::MAX >> 1)?.is_none();
    if config.role == Role::Hub {
        if !undecided {
            return Err(Error::Refused(
                "config.toml makes this host a hub; write role = \"satellite\" into it first",
            ));
        }
        if !Devices::load(state.path())?.list().is_empty() {
            return Err(Error::Refused(
                "this host is a hub with paired devices; to change that, write \
                 role = \"satellite\" into config.toml",
            ));
        }
    }
    let identity = Identity::load_or_create(state)?;
    let membership = Arc::new(Membership::load(state, &config.name)?);
    let clock = SystemClock::shared();
    let joining = membership.join(&identity, code, &*clock);
    let (joined, devices) = runtime()?.block_on(joining)?;
    if undecided {
        state.create_private(CONFIG, SATELLITE)?;
    }
    let hub = joined.hub_name;
    Ok(Reply::Joined { hub, devices })
}

/// The devices of the hub, on a satellite.
pub(super) fn hub_devices(devices: &[HubDevice], out: &Out) -> Result<bool> {
    if !out.json(&devices)? {
        out.text(&match devices {
            [] => "The hub has named no device yet.\n".to_owned(),
            devices => print::hub_devices(devices),
        })?;
    }
    Ok(true)
}

/// The device with these digits, this identifier or this name.
fn find_device<'a>(devices: &'a [HubDevice], wanted: &str) -> Result<&'a HubDevice> {
    let bare = |digits: &str| -> String {
        let shown = digits.chars().filter(|one| !one.is_whitespace());
        shown.map(|one| one.to_ascii_uppercase()).collect()
    };
    let digits = bare(wanted);
    if digits.len() == 16 && digits.chars().all(|one| one.is_ascii_hexdigit()) {
        // Never taken as a name: the hub chooses the names, and could give a key
        // of its own the name that the owner is about to type.
        let found = devices.iter().find(|known| bare(&known.check) == digits);
        return found.ok_or(Error::NotFound(
            "device with these digits; the hub lists other keys, or has not heard of it",
        ));
    }
    let names = devices.iter().map(|known| (known.device, &*known.name));
    let device: DeviceId = super::remote::find(names, wanted)?;
    let mut devices = devices.iter();
    devices.find(|known| known.device == device).ok_or(ODD)
}

pub(super) fn accept(state: &StateDir, wanted: &str, out: &Out) -> Result<bool> {
    let devices = match ask(state, &Request::Devices)? {
        Reply::HubDevices { devices } => devices,
        Reply::Devices { .. } => {
            return Err(Error::Refused(
                "this host is a hub; it accepts the devices that `yebisu-bell pair` paired",
            ));
        }
        _ => return Err(ODD),
    };
    let known = find_device(&devices, wanted)?;
    let accept = Request::Accept {
        device: known.device,
        check: known.check.clone(),
    };
    let reply = ask(state, &accept)?;
    if !matches!(reply, Reply::Accepted {}) {
        return Err(ODD);
    }
    if !out.json(&reply)? {
        out.text(&print::accepted(known))?;
    }
    Ok(true)
}
