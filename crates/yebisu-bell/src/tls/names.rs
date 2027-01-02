//! What this host is reachable as, and the private ranges the CA is
//! constrained to.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The address ranges the CA may vouch for, as `(network, prefix length)`.
/// A leaf only ever carries addresses inside them.
pub(super) const PRIVATE_NETWORKS: &[(IpAddr, u8)] = &[
    (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8),
    (IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)), 12),
    (IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)), 16),
    // Carrier-grade NAT, where Tailscale hands out its 100.x addresses.
    (IpAddr::V4(Ipv4Addr::new(100, 64, 0, 0)), 10),
    (IpAddr::V4(Ipv4Addr::new(169, 254, 0, 0)), 16),
    (IpAddr::V4(Ipv4Addr::new(127, 0, 0, 0)), 8),
    // Unique local addresses; Tailscale's fd7a:115c:a1e0::/48 is inside.
    (IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 0)), 8),
    // Link-local needs a zone index no URL can carry: permitted, never listed.
    (IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0)), 10),
    (IpAddr::V6(Ipv6Addr::LOCALHOST), 128),
];

/// The DNS subtrees the CA may vouch for: each name and its subdomains.
/// Not `ts.net`: a stolen CA key would vouch for every tailnet, and
/// Tailscale is reached by its address anyway.
pub(super) const LOCAL_DOMAINS: &[&str] = &["local", "localhost"];

/// The names a server certificate lists. Sorted and deduplicated, so two
/// lists of the same names compare equal and a refresh can tell nothing
/// changed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Names {
    pub dns: Vec<String>,
    pub ips: Vec<IpAddr>,
}

impl Names {
    /// Names from `addresses` and `host`: addresses outside the private
    /// ranges and link-local addresses are dropped, loopback and `localhost` are
    /// always added, and `host` (a host name, `.local` or a domain allowed)
    /// becomes `LABEL.local` when its first label is a valid DNS label.
    pub fn new(addresses: impl IntoIterator<Item = IpAddr>, host: Option<&str>) -> Self {
        let mut ips: Vec<IpAddr> = addresses
            .into_iter()
            // Transient, self-assigned adapters must not rotate the certificate
            // of a stable Tailscale/LAN connection. IPv6 also needs a zone ID.
            .filter(|ip| {
                is_private(*ip)
                    && !match ip {
                        IpAddr::V4(ip) => ip.is_link_local(),
                        IpAddr::V6(ip) => ip.is_unicast_link_local(),
                    }
            })
            .chain([
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(Ipv6Addr::LOCALHOST),
            ])
            .collect();
        ips.sort_unstable();
        ips.dedup();
        let mut names = Self {
            dns: vec!["localhost".to_owned()],
            ips,
        };
        if let Some(label) = host.and_then(mdns_label) {
            names.add_dns(format!("{label}.local"));
        }
        names.normalize();
        names
    }

    /// The names a certificate lists; one that cannot be read lists nothing.
    pub(super) fn from_certificate(der: &[u8]) -> Self {
        use x509_parser::extensions::GeneralName;
        let mut names = Self::default();
        let Ok((_, certificate)) = x509_parser::parse_x509_certificate(der) else {
            return names;
        };
        let Ok(Some(alternatives)) = certificate.subject_alternative_name() else {
            return names;
        };
        for name in &alternatives.value.general_names {
            match name {
                GeneralName::DNSName(dns) => {
                    names
                        .dns
                        .push(dns.trim_end_matches('.').to_ascii_lowercase());
                }
                GeneralName::IPAddress(bytes) => {
                    let ip = match bytes.len() {
                        4 => <[u8; 4]>::try_from(*bytes).map(IpAddr::from).ok(),
                        16 => <[u8; 16]>::try_from(*bytes).map(IpAddr::from).ok(),
                        _ => None,
                    };
                    names.ips.extend(ip);
                }
                _ => {}
            }
        }
        names.ips.sort_unstable();
        names.ips.dedup();
        names.normalize();
        names
    }

    /// Adds a DNS name, keeping the list sorted. A name outside
    /// [`LOCAL_DOMAINS`] would make the leaf fail verification, so it is ignored.
    fn add_dns(&mut self, name: impl Into<String>) {
        let name = name.into().trim_end_matches('.').to_ascii_lowercase();
        if !is_local_domain(&name) {
            return;
        }
        self.dns.push(name);
        self.normalize();
    }

    fn normalize(&mut self) {
        self.dns.sort_unstable();
        self.dns.dedup();
    }
}

/// Whether `ip` is inside one of [`PRIVATE_NETWORKS`].
pub(crate) fn is_private(ip: IpAddr) -> bool {
    PRIVATE_NETWORKS.iter().any(|network| within(ip, *network))
}

/// Whether `name` is one of [`LOCAL_DOMAINS`] or below one.
fn is_local_domain(name: &str) -> bool {
    LOCAL_DOMAINS.iter().any(|domain| {
        name == *domain
            || name
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.len() > 1 && prefix.ends_with('.'))
    })
}

fn within(ip: IpAddr, (network, prefix): (IpAddr, u8)) -> bool {
    match (ip, network) {
        (IpAddr::V4(ip), IpAddr::V4(network)) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
            u32::from(ip) & mask == u32::from(network) & mask
        }
        (IpAddr::V6(ip), IpAddr::V6(network)) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
            u128::from(ip) & mask == u128::from(network) & mask
        }
        _ => false,
    }
}

/// The lowercase first label of `host` when it is a valid DNS label, the
/// name mDNS answers for as `LABEL.local`.
fn mdns_label(host: &str) -> Option<String> {
    let label = host.split('.').next()?.to_ascii_lowercase();
    let valid = !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    valid.then_some(label)
}

/// This host's name as the kernel knows it.
pub fn host_name() -> Option<String> {
    let uname = rustix::system::uname();
    let name = uname.nodename().to_str().ok()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}
