//! Checks that follow the hand's part with the prepared host: it answered over
//! the local network, no other saved host shares its pin, and the path that was
//! typed is the one on the card. An address, a path or a name of a host is never
//! in what they say.
use super::{Finding, Label, found, later, refuse, state_dir};
use crate::{Result, app::Smoke, device_check::practice, hosts};
use gpui::Context;
use std::{net::IpAddr, path::Path};

pub(super) fn start(app: &Smoke, label: Label, cx: &mut Context<Smoke>) -> Result<()> {
    match label.name.as_str() {
        "local_network" => {
            let typed = app.setup_input.text.trim().to_owned();
            let answered = !app.setup.fingerprints.is_empty();
            let nearby = app.shell.hosts_sheet.nearby_status();
            label.record(local_network(&typed, answered, nearby));
        }
        "same_path" => {
            let asked = label.turn.place.as_ref().and_then(|place| place.text());
            label.record(same_path(asked.as_deref(), app.host_entry.saved_path()));
        }
        "same_pin" => {
            let target = app.terminal.reconnect.target.clone();
            let root = state_dir()?;
            later(label, cx, move || found(same_pin(&root, &target)));
        }
        other => return refuse(format!("no check {other}")),
    }
    Ok(())
}

/// The address behind `user@`, without a port.
fn address(typed: &str) -> Option<IpAddr> {
    let host = herdr_ssh::Target::parse(typed).ok()?.host;
    host.trim_matches(['[', ']']).parse().ok()
}

/// Whether iPadOS lets an app reach it only with the permission for the local
/// network. A tailnet's addresses (100.64.0.0/10) and this iPad's own are none.
fn is_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_private() || address.is_link_local(),
        IpAddr::V6(address) => address.is_unique_local() || address.is_unicast_link_local(),
    }
}

/// A host key came from an address in the home network, which iPadOS does not let
/// through without the permission. `nearby` is how the search for devices stands.
fn local_network(typed: &str, answered: bool, nearby: &str) -> Finding {
    match address(typed) {
        Some(address) if is_local(address) => {}
        _ => return Finding::Open("no address of the home network was typed".into()),
    }
    if !answered {
        return Finding::Bad("no host key came from the home network".into());
    }
    if ["waiting for permission", "unavailable"].contains(&nearby) {
        return Finding::Bad(format!("a key came, and the search nearby is {nearby}"));
    }
    Finding::Good(format!(
        "a host key from the home network, and the search nearby is {nearby}"
    ))
}

/// The saved path is the one on the card, byte for byte.
fn same_path(asked: Option<&str>, saved: Option<&str>) -> Finding {
    let Some(asked) = asked else {
        return Finding::Open("the card shows no path".into());
    };
    let Some(saved) = saved else {
        return Finding::Open("no path is saved".into());
    };
    if asked == saved {
        return Finding::Good("equal".into());
    }
    let both = asked.bytes().zip(saved.bytes());
    let first = both.take_while(|(asked, saved)| asked == saved).count();
    Finding::Bad(format!("they differ from byte {} on", first + 1))
}

/// The saved host on the screen is the only one with its host key's name.
fn same_pin(root: &Path, target: &str) -> Result<String> {
    if target.is_empty() || practice::name(target).is_some() {
        return refuse("no saved host is on the screen");
    }
    let saved = hosts::Store {
        root: root.to_owned(),
    }
    .load_hosts()
    // The reason can name a saved host, which is never recorded.
    .map_err(|_| crate::Error::DeviceCheck("the saved hosts cannot be read".into()))?;
    let Ok(pin) = hosts::routes::pin_name(&saved, target) else {
        return refuse("the host on the screen has no pin");
    };
    match hosts::pin_owners::owners(&saved, &pin).len() {
        1 => Ok("1 saved host has this pin".to_owned()),
        0 => refuse("the host on the screen is not saved"),
        count => refuse(format!("{count} saved hosts share this pin")),
    }
}

#[cfg(test)]
#[path = "auto_hosts_tests.rs"]
mod tests;
