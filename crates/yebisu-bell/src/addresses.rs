//! Where devices and other hosts reach this one, best first. A phone that acts
//! in the background tries the first address first, so a dead one at the front
//! costs seconds of the owner's time.

use crate::tls::is_private;
use std::net::IpAddr;

/// Addresses given out at most; a device races all of them.
pub const MAX_ADDRESSES: usize = 8;

/// How likely a device is to get through, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Works from anywhere the owner's tailnet does.
    Tailscale,
    /// Works in the same network.
    Lan,
    /// Containers and virtual machines of this host; nothing outside gets there.
    Bridge,
    /// This host itself, listed only when the server listens nowhere else.
    Loopback,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub ip: IpAddr,
    pub interface: String,
    pub reach: Reach,
}

/// This host's interfaces now, by name. Blocking but quick; a failure reads as
/// no interface.
pub fn interfaces() -> Vec<(String, IpAddr)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|interface| (interface.name.clone(), interface.ip()))
        .collect()
}

/// The addresses a server that listens on `listen` is reached at. Public
/// addresses are left out because the certificate authority cannot vouch for
/// them, and link-local ones because no URL can carry their zone.
pub fn rank(interfaces: &[(String, IpAddr)], listen: IpAddr) -> Vec<Address> {
    let mut found: Vec<Address> = Vec::new();
    for (interface, ip) in interfaces {
        let ip = ip.to_canonical();
        let usable = is_private(ip) && !link_local(ip) && listens(listen, ip);
        if usable && found.iter().all(|known| known.ip != ip) {
            found.push(Address {
                ip,
                interface: interface.clone(),
                reach: reach(interface, ip),
            });
        }
    }
    if !listen.is_loopback() {
        found.retain(|address| address.reach != Reach::Loopback);
    }
    // Stable, so the system's own order decides between equals.
    found.sort_by_key(|address| (address.reach, address.ip.is_ipv6()));
    found.truncate(MAX_ADDRESSES);
    found
}

/// `https://ADDRESS:PORT` for each address. `local` is this host's `.local`
/// name; it survives a new LAN address, so it follows the LAN addresses.
pub fn urls(addresses: &[Address], local: Option<&str>, port: u16) -> Vec<String> {
    let name = local.filter(|_| addresses.iter().any(|address| address.reach == Reach::Lan));
    let split = addresses.partition_point(|address| address.reach <= Reach::Lan);
    let url = |address: &Address| match address.ip {
        IpAddr::V4(ip) => format!("https://{ip}:{port}"),
        IpAddr::V6(ip) => format!("https://[{ip}]:{port}"),
    };
    addresses[..split]
        .iter()
        .map(url)
        .chain(name.map(|name| format!("https://{name}:{port}")))
        .chain(addresses[split..].iter().map(url))
        .collect()
}

/// Whether every way to a hub at `urls` goes through the local network, where
/// its router can give it another address at any time.
pub fn only_local(urls: &[String]) -> bool {
    let reaches = urls.iter().filter_map(|url| {
        let (host, _) = crate::link::target(url)?;
        Some(reach("", host.parse().ok()?))
    });
    let (mut lan, mut anywhere) = (false, false);
    for reach in reaches {
        lan |= reach == Reach::Lan;
        anywhere |= reach == Reach::Tailscale;
    }
    lan && !anywhere
}

fn listens(listen: IpAddr, ip: IpAddr) -> bool {
    match listen {
        // An IPv6 wildcard socket also takes IPv4 on Linux and macOS.
        IpAddr::V6(any) if any.is_unspecified() => true,
        IpAddr::V4(any) if any.is_unspecified() => ip.is_ipv4(),
        one => one.to_canonical() == ip,
    }
}

fn link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unicast_link_local(),
    }
}

fn reach(interface: &str, ip: IpAddr) -> Reach {
    const BRIDGES: &[&str] = &[
        "br-", "bridge", "cali", "cni", "docker", "flannel", "lxc", "lxd", "podman", "vboxnet",
        "veth", "virbr", "vmnet",
    ];
    if ip.is_loopback() {
        return Reach::Loopback;
    }
    if BRIDGES.iter().any(|prefix| interface.starts_with(prefix)) {
        return Reach::Bridge;
    }
    let tailscale = match ip {
        IpAddr::V4(ip) => ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]),
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    };
    if tailscale {
        Reach::Tailscale
    } else {
        Reach::Lan
    }
}

#[cfg(test)]
mod tests;
