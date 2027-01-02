//! Online computers of a tailnet, from `tailscale status --json`.
use super::{Address, Candidate, Source, SshTarget, name, target};
use crate::{Error, Result};
use serde_json::Value;
use std::net::IpAddr;

/// The longest status read, in bytes. A peer takes about 1,200.
pub const MAX_TAILNET_BYTES: usize = 2 * 1024 * 1024;
/// Rows from one tailnet at most.
const MAX_PEERS: usize = 256;
/// Addresses kept for one peer.
const MAX_ADDRESSES: usize = 4;

/// Systems whose peers cannot run agents that yebisu reaches over SSH. A
/// system this list does not know stays, so nothing disappears unexplained.
const NOT_REACHABLE: [&str; 7] = [
    // keep-sorted start
    "android", "ios", "ipados", "js", "tvos", "visionos", "windows",
    // keep-sorted end
];

/// Peers that Mullvad runs as exit nodes.
const EXIT_NODES: &str = ".mullvad.ts.net";

/// What one tailnet status holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TailnetReport {
    /// Whether Tailscale is connected. When it is not, no peer is listed.
    pub running: bool,
    /// The online computers, sorted by name.
    pub candidates: Vec<Candidate>,
    /// Computers of the tailnet that are offline now.
    pub offline: usize,
    /// Online computers over the limit of 256.
    pub left_out: usize,
}

/// Reads the output of `tailscale status --json`, run on the saved computer
/// `seen_on`. Peers with fields that cannot be read are skipped.
pub fn read_tailscale_status(json: &[u8], seen_on: Option<&SshTarget>) -> Result<TailnetReport> {
    if json.len() > MAX_TAILNET_BYTES {
        return Err(Error::TooLarge {
            what: "the Tailscale status",
            limit: MAX_TAILNET_BYTES,
        });
    }
    let status = serde_json::from_slice::<Value>(json)
        .ok()
        .filter(Value::is_object)
        .ok_or(Error::Invalid("the Tailscale status"))?;
    // A disconnected Tailscale still lists the peers it knew.
    let state = text(&status, "BackendState");
    let mut report = TailnetReport {
        running: state.is_empty() || state == "Running",
        ..TailnetReport::default()
    };
    if !report.running {
        return Ok(report);
    }
    // Peers keep a DNSName when their tailnet has no DNS to answer for it.
    let named = status
        .get("CurrentTailnet")
        .and_then(|tailnet| tailnet.get("MagicDNSEnabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let peers = status.get("Peer").and_then(Value::as_object);
    for peer in peers.into_iter().flat_map(|peers| peers.values()) {
        let Some(candidate) = machine(peer, named) else {
            continue;
        };
        if flag(peer, "Online") {
            report.candidates.push(Candidate {
                seen_on: seen_on.cloned(),
                ..candidate
            });
        } else {
            report.offline += 1;
        }
    }
    report
        .candidates
        .sort_by(|a, b| (&a.name, &a.address).cmp(&(&b.name, &b.address)));
    report.left_out = report.candidates.len().saturating_sub(MAX_PEERS);
    report.candidates.truncate(MAX_PEERS);
    Ok(report)
}

fn text<'a>(object: &'a Value, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn flag(object: &Value, key: &str) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or_default()
}

/// The row for a peer that is a computer of this tailnet, online or not. Its
/// name is the one people type after `ssh`, the first part of its DNS name.
/// The name its system reports may be shared by several machines. `named` is
/// whether DNS names of this tailnet resolve.
fn machine(peer: &Value, named: bool) -> Option<Candidate> {
    let system = text(peer, "OS");
    if NOT_REACHABLE
        .iter()
        .any(|os| os.eq_ignore_ascii_case(system))
        || flag(peer, "ShareeNode")
        || flag(peer, "Expired")
    {
        return None;
    }
    let listed = peer.get("TailscaleIPs").and_then(Value::as_array);
    let mut addresses: Vec<IpAddr> = Vec::new();
    for address in listed.into_iter().flatten().filter_map(Value::as_str) {
        if let Ok(address) = address.parse::<IpAddr>()
            && !target::is_loopback(&address.to_string())
            && !addresses.contains(&address)
            && addresses.len() < MAX_ADDRESSES
        {
            addresses.push(address);
        }
    }
    // IPv4 first: people know it, and it needs no brackets.
    addresses.sort_by_key(IpAddr::is_ipv6);

    let dns = target::host_name(text(peer, "DNSName")).ok();
    if dns.as_ref().is_some_and(|dns| dns.ends_with(EXIT_NODES)) {
        return None;
    }
    let host = match &dns {
        Some(dns) if named || addresses.is_empty() => dns.clone(),
        _ => addresses.first()?.to_string(),
    };
    let label = dns.as_deref().and_then(|dns| dns.split('.').next());
    let address = Address::from_parts(None, &host, target::DEFAULT_PORT).ok()?;
    if target::is_loopback(address.host()) {
        return None;
    }
    let also = addresses
        .iter()
        .map(IpAddr::to_string)
        .chain(dns.clone())
        .filter(|address| *address != host)
        .collect();
    Some(Candidate {
        name: name::display(label.unwrap_or_else(|| text(peer, "HostName")), &host),
        also,
        ..Candidate::new(Source::Tailscale, "", address)
    })
}
