//! A host's ET destination (E2a): the name or address the owner typed, its
//! limit, and the check that applies the limit to what the name resolves to
//! before any ET byte is sent (docs/et-transport.md, "Destination limit").
//!
//! The default limit is Tailscale only: only an address inside Tailscale's
//! 100.64.0.0/10 (https://tailscale.com/docs/concepts/tailscale-ip-addresses)
//! is ever dialed, also when the name resolves to others besides: the
//! client id travels in clear, and on the tailnet WireGuard hides it from
//! the path (threat T9). A host the owner set to no limit dials the first
//! IPv4 address the name resolves to, on any network, except the classes
//! `never_dialed` names. Under no limit the destination is optional: without
//! one, the name is the host's own address, the one SSH connects to
//! (`host_address`).
use crate::hosts::mutants::{Mutant, mutated};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};

/// Which addresses of a host's ET destination may carry ET (owner,
/// 2026-12-21: Tailscale is not always available).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    /// Only an address inside 100.64.0.0/10.
    Tailscale,
    /// Any IPv4 address the destination resolves to, apart from the classes
    /// no limit still refuses (`never_dialed`). Only etserver's own port
    /// guard on the host (H2) limits who can reach the session then.
    Any,
}

/// Tailscale only: a host saved before the setting existed, a host the
/// owner switches to ET, and an entry that names no limit all read as it.
impl Default for Limit {
    fn default() -> Self {
        if mutated(Mutant::EtLimitByDefault) {
            Self::Any
        } else {
            Self::Tailscale
        }
    }
}

impl Limit {
    /// The value saved in the settings file.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Tailscale => "tailscale",
            Self::Any => "any",
        }
    }

    /// The limit saved as `name`; `None` for any other text.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "tailscale" => Some(Self::Tailscale),
            "any" => Some(Self::Any),
            _ => None,
        }
    }
}

/// A saved host's ET setting: where its Herdr 2 links dial ET, and which of
/// the addresses that resolves to may carry it. Only a host set to no limit
/// goes without a destination of its own (owner, 2026-12-21): its dial
/// resolves the host's own address instead (`name_for`). Tailscale only
/// always has one, so the fields are reached through `new` and `at` only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostEt {
    destination: Option<Destination>,
    limit: Limit,
}

impl HostEt {
    /// ET at `destination`, under `limit`.
    pub(crate) fn at(destination: Destination, limit: Limit) -> Self {
        Self {
            destination: Some(destination),
            limit,
        }
    }

    /// The setting of `destination`, or of none, under `limit`. Tailscale
    /// only refuses none as empty; no limit takes it.
    pub(crate) fn new(
        destination: Option<Destination>,
        limit: Limit,
    ) -> Result<Self, DestinationError> {
        let optional = limit == Limit::Any && !mutated(Mutant::EtEmptyRefused);
        if destination.is_none() && !optional {
            return Err(DestinationError::Empty);
        }
        Ok(Self { destination, limit })
    }

    /// The destination the owner typed; `None` resolves the host's own
    /// address.
    pub(crate) fn destination(&self) -> Option<&Destination> {
        self.destination.as_ref()
    }

    pub(crate) fn limit(&self) -> Limit {
        self.limit
    }

    /// The name a dial of the saved `target` resolves: the destination the
    /// owner typed, which always wins, else the host's own address
    /// (`host_address`). `None` when the host has no such name: its
    /// address is IPv6, which ET never dials.
    pub(crate) fn name_for(&self, target: &str) -> Option<Destination> {
        match &self.destination {
            Some(_) if mutated(Mutant::EtHostAddressFirst) => host_address(target),
            Some(destination) => Some(destination.clone()),
            None if mutated(Mutant::EtNoHostAddress) => None,
            None => host_address(target),
        }
    }
}

/// The address SSH connects to for the saved `target` (`user@host[:port]`):
/// its host part (herdr-ssh `exec/legs.rs`, `tcp`), as a destination. The
/// target's grammar is the destination's, apart from an IPv6 address in
/// brackets: `None` for one, and for a target that does not parse.
pub(crate) fn host_address(target: &str) -> Option<Destination> {
    let target = herdr_ssh::Target::parse(target).ok()?;
    Destination::parse(&target.host).ok()
}

/// etserver's port (ET:etc/et.cfg:5-6).
pub(crate) const ET_PORT: u16 = 2022;
/// The longest destination: a DNS name's limit.
pub(crate) const MAX_DESTINATION_BYTES: usize = 253;
/// The longest label of a name.
const MAX_LABEL_BYTES: usize = 63;

/// A destination that parsed: ASCII letters, digits, `-` and `.` in
/// non-empty labels, lowercase. An address literal is a name of digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Destination(String);

/// Why a typed destination was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DestinationError {
    Empty,
    TooLong,
    Character,
    Label,
}

impl DestinationError {
    /// The reason shown under the field.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Empty => "Type the host's name or address.",
            Self::TooLong => "A name is at most 253 characters.",
            Self::Character => "Use letters, digits, '-' and '.' only.",
            Self::Label => "Each part between dots needs 1 to 63 characters.",
        }
    }
}

impl Destination {
    /// Parses `text` with its surrounding spaces removed.
    pub(crate) fn parse(text: &str) -> Result<Self, DestinationError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(DestinationError::Empty);
        }
        if text.len() > MAX_DESTINATION_BYTES {
            return Err(DestinationError::TooLong);
        }
        if !text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.')
        {
            return Err(DestinationError::Character);
        }
        let labels_valid = text.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= MAX_LABEL_BYTES
                && !label.starts_with('-')
                && !label.ends_with('-')
        });
        if !labels_valid {
            return Err(DestinationError::Label);
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `address` is in Tailscale's 100.64.0.0/10.
pub(crate) fn in_tailnet(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 100 && (second & 0b1100_0000) == 0b0100_0000
}

/// Whether ET never dials `address`, under either limit (owner, 2026-12-21,
/// review N1): this network 0.0.0.0/8, loopback 127.0.0.0/8, link-local
/// 169.254.0.0/16, multicast 224.0.0.0/4, and the reserved 240.0.0.0/4 with
/// the broadcast address 255.255.255.255. None of them reaches an etserver
/// on the owner's hosts. A DNS sinkhole answers 0.0.0.0, and a connect to it
/// reaches this device, so whatever listens here would read the client id.
/// Each class has its own mutant, so a test can let that class through.
fn never_dialed(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    (first == 0 && !mutated(Mutant::EtDialsThisNetwork))
        || (first == 127 && !mutated(Mutant::EtDialsLoopback))
        || (first == 169 && second == 254 && !mutated(Mutant::EtDialsLinkLocal))
        || ((224..=239).contains(&first) && !mutated(Mutant::EtDialsMulticast))
        || (first >= 240 && !mutated(Mutant::EtDialsReserved))
}

/// The address ET dials, on etserver's port: under [`Limit::Tailscale`] the
/// first resolved address inside the tailnet, under [`Limit::Any`] the
/// first resolved address that `never_dialed` does not refuse, in the
/// resolver's order. `None` when no address qualifies. An IPv4-mapped IPv6
/// address counts as its IPv4 address; no other IPv6 address is dialed
/// under either limit.
///
/// This is the only place the limit applies: the session dials this one
/// address for its whole life, reconnections included (`client.rs`).
pub(crate) fn pick(
    addresses: impl IntoIterator<Item = SocketAddr>,
    limit: Limit,
) -> Option<SocketAddrV4> {
    let tailscale_only = limit == Limit::Tailscale || mutated(Mutant::EtLimitIgnored);
    addresses.into_iter().find_map(|address| {
        let v4 = match address.ip() {
            IpAddr::V4(v4) => v4,
            IpAddr::V6(v6) => v6.to_ipv4_mapped()?,
        };
        let allowed = !never_dialed(v4)
            && (!tailscale_only || in_tailnet(v4) || mutated(Mutant::EtAnyAddress));
        allowed.then_some(SocketAddrV4::new(v4, ET_PORT))
    })
}

/// Resolves `destination` with the system resolver. Blocking: called on the
/// connection's worker thread only, never the UI thread.
#[cfg(target_os = "ios")]
pub(crate) fn system_resolve(destination: &Destination) -> std::io::Result<Vec<SocketAddr>> {
    use std::net::ToSocketAddrs as _;
    Ok((destination.as_str(), ET_PORT).to_socket_addrs()?.collect())
}
