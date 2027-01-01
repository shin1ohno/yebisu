//! Checks that follow the hand's part with the prepared host: it answered over
//! the local network, no other saved host shares its pin, and the path that was
//! typed is the one on the card. An address, a path or a name of a host is never
//! in what they say.
use super::{Finding, Label, files, found, key, later, refuse, state_dir};
use crate::{
    Error, Result,
    app::Smoke,
    device_check::{practice, prepared, recorder},
    hosts,
};
use gpui::Context;
use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher as _, Hasher as _},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};
use yebisu_check::event::Event;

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
        "hosts_listed" => {
            let (root, painted) = (state_dir()?, recorder::listed_hosts());
            let place = label.turn.place.clone();
            later(label, cx, move || {
                found(listed(&root, painted.as_deref(), place.as_deref()))
            });
        }
        "hosts_mark" => {
            let (root, place) = (state_dir()?, label.turn.place.clone());
            later(label, cx, move || {
                found(saved(&root).and_then(|saved| told(&saved, place.as_deref())))
            });
        }
        "hosts_same" => same_hosts(label, state_dir()?, cx),
        name @ ("trusted_x1" | "trusted_x2") => {
            let root = state_dir()?;
            let first = name == "trusted_x1";
            later(label, cx, move || trusted(&root, prepared::known(), first));
        }
        other => return refuse(format!("no check {other}")),
    }
    Ok(())
}

/// The addresses in the file of the saved hosts, in its order.
fn saved(root: &Path) -> Result<Vec<String>> {
    let saved = hosts::Store {
        root: root.to_owned(),
    }
    .load_hosts();
    // The reason can name a saved host, which is never recorded.
    let saved = saved.map_err(|_| Error::DeviceCheck("the saved hosts cannot be read".into()))?;
    Ok(saved.targets)
}

/// What is told of the saved hosts: whether they are the same later in this session,
/// and nothing anywhere else.
fn told(saved: &[String], place: Option<&files::Place>) -> Result<String> {
    let secret = place.map(secret).transpose()?.unwrap_or_default();
    Ok(format!(
        "{MARK}{}",
        key::mark(&secret, saved.join("\n").as_bytes())
    ))
}

const MARK: &str = "mark ";
/// Beside the session, and in no result.
const SECRET: &str = "hosts.secret";

/// What makes a mark one that nobody can try out. Results are in the repository, and the
/// few addresses of a home network are soon guessed.
fn secret(place: &files::Place) -> Result<String> {
    /// Two checks of one gesture run at the same time.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let path = place.dir.join(SECRET);
    if let Some(kept) = std::fs::read_to_string(&path)
        .ok()
        .filter(|kept| !kept.is_empty())
    {
        return Ok(kept);
    }
    // The keys of a new hasher come from the system's random numbers.
    let word = || RandomState::new().build_hasher().finish();
    let made = format!("{:016x}{:016x}", word(), word());
    std::fs::write(&path, &made)?;
    Ok(made)
}

/// The Hosts sheet paints a row for every saved host and for no other.
fn listed(root: &Path, painted: Option<&[String]>, place: Option<&files::Place>) -> Result<String> {
    let Some(painted) = painted else {
        return refuse("the list of the hosts is not on the screen");
    };
    let saved = saved(root)?;
    let painted = painted.iter().filter(|host| practice::name(host).is_none());
    if !painted.eq(saved.iter()) {
        return refuse("the rows are not those of the saved hosts");
    }
    told(&saved, place)
}

/// Compares the saved hosts with what the first check of this session saw.
fn same_hosts(label: Label, root: PathBuf, cx: &mut Context<Smoke>) {
    let Some(place) = label.turn.place.clone() else {
        return label.record(Finding::Open("no session runs".into()));
    };
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            let events = place.when_written(&executor).await;
            let found = events.and_then(|events| {
                let first = events.iter().find_map(|event| match &event.event {
                    Event::Auto {
                        name,
                        ok: true,
                        detail,
                        ..
                    } if ["hosts_listed", "hosts_mark"].contains(&name.as_str()) => {
                        Some(detail.clone())
                    }
                    _ => None,
                });
                Ok((first, told(&saved(&root)?, Some(&place))?))
            });
            label.record(match found {
                Ok((None, _)) => Finding::Open("nothing read them before".into()),
                Ok((Some(first), now)) if first == now => Finding::Good(now),
                Ok(_) => Finding::Bad("the saved hosts are not the same".into()),
                Err(error) => Finding::Bad(error.to_string()),
            });
        })
        .detach();
}

/// The key that yebisu trusts for the prepared host is the one that `host.sh` made.
fn trusted(root: &Path, host: Option<prepared::Prepared>, first: bool) -> Finding {
    let Some(host) = host else {
        return Finding::Open("no prepared host".into());
    };
    let (address, made) = if first {
        (host.x1, host.x1_key)
    } else {
        (host.x2, host.x2_key)
    };
    let store = hosts::Store {
        root: root.to_owned(),
    };
    // Each line is an algorithm and a fingerprint. A reason may name the host.
    let Ok(trusted) = store.fingerprints(&address) else {
        return Finding::Open("no key is trusted for it yet".into());
    };
    let mut keys = trusted.lines().map(|line| line.split_whitespace().last());
    if !made.is_empty() && keys.all(|key| key == Some(made.trim())) {
        Finding::Good("the key that the host was made with".into())
    } else {
        Finding::Bad("another key is trusted for it".into())
    }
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
    .map_err(|_| Error::DeviceCheck("the saved hosts cannot be read".into()))?;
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
