//! A host's ET destination (E2a): the tailnet name or address the owner
//! typed, and the check that it resolves inside Tailscale's
//! 100.64.0.0/10 before any ET byte is sent (docs/et-transport.md,
//! "Mitigations adopted" 1, https://tailscale.com/docs/concepts/tailscale-ip-addresses).
//! Only an address inside that range is ever dialed, also when the name
//! resolves to others besides: the client id travels in clear, and on the
//! tailnet WireGuard hides it from the path (threat T9).
use crate::hosts::mutants::{Mutant, mutated};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};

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
            Self::Empty => "Type the host's tailnet name.",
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

/// The first resolved address inside the tailnet, on etserver's port; `None`
/// when no address is inside it. An IPv4-mapped IPv6 address counts as its
/// IPv4 address; no other IPv6 address is dialed.
pub(crate) fn pick(addresses: impl IntoIterator<Item = SocketAddr>) -> Option<SocketAddrV4> {
    addresses.into_iter().find_map(|address| {
        let v4 = match address.ip() {
            IpAddr::V4(v4) => v4,
            IpAddr::V6(v6) => v6.to_ipv4_mapped()?,
        };
        (in_tailnet(v4) || mutated(Mutant::EtAnyAddress)).then_some(SocketAddrV4::new(v4, ET_PORT))
    })
}

/// Resolves `destination` with the system resolver. Blocking: called on the
/// connection's worker thread only, never the UI thread.
#[cfg(target_os = "ios")]
pub(crate) fn system_resolve(destination: &Destination) -> std::io::Result<Vec<SocketAddr>> {
    use std::net::ToSocketAddrs as _;
    Ok((destination.as_str(), ET_PORT).to_socket_addrs()?.collect())
}
