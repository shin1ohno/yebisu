//! `user@host[:port]`, the one way yebisu writes an SSH target.
//!
//! This accepts and refuses the same text as `herdr_ssh::Target`, which the
//! app connects with, and gives the same parts. The host becomes the name a
//! key is pinned under, so each host has one spelling: lower case, without a
//! final dot, and an IPv6 address in its short form.
use crate::{Error, Result};
use std::net::{IpAddr, Ipv6Addr};

/// The port `ssh` uses when none is written.
pub(super) const DEFAULT_PORT: u16 = 22;
const MAX_USER_BYTES: usize = 256;
const MAX_HOST_BYTES: usize = 253;
const MAX_LABEL_BYTES: usize = 63;

/// An SSH target yebisu can save: an account, a host and a port.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SshTarget {
    user: String,
    host: String,
    port: u16,
}

impl SshTarget {
    /// Reads `user@host`, `user@host:port` or `user@[ipv6]:port`.
    pub fn parse(text: &str) -> Result<Self> {
        Address::parse(text)?
            .target()
            .ok_or(Error::Target("write the user first, as in user@host"))
    }

    /// The account on the host, as written.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The host name or address, without brackets.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port, 22 when none was written.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The shortest text that reads back as this target.
    pub fn text(&self) -> String {
        Address::from(self).text()
    }
}

/// An SSH target whose account may not be known yet.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Address {
    user: Option<String>,
    host: String,
    port: u16,
}

impl From<&SshTarget> for Address {
    fn from(target: &SshTarget) -> Self {
        Self {
            user: Some(target.user.clone()),
            host: target.host.clone(),
            port: target.port,
        }
    }
}

impl Address {
    /// Reads a target with the grammar of [`SshTarget`], where `user@` may be
    /// missing.
    pub fn parse(text: &str) -> Result<Self> {
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Error::Target("it has a space or a control character"));
        }
        if text.contains(',') {
            return Err(Error::Target("it has a comma"));
        }
        if text.starts_with("ssh://") {
            return Err(Error::Target("write user@host, not an ssh:// address"));
        }
        let (user, place) = match text.split_once('@') {
            Some((user, place)) => (Some(checked_user(user)?), place),
            None => (None, text),
        };
        let (host, port) = match place.strip_prefix('[') {
            Some(inner) => {
                let (address, port) = inner
                    .split_once(']')
                    .ok_or(Error::Target("the IPv6 address has no closing ]"))?;
                let address: Ipv6Addr = address
                    .parse()
                    .map_err(|_| Error::Target("the brackets do not hold an IPv6 address"))?;
                (address.to_string(), port)
            }
            None => {
                let (host, port) = place.split_at(place.find(':').unwrap_or(place.len()));
                if port.matches(':').nth(1).is_some() {
                    return Err(Error::Target("write an IPv6 address as [address]:port"));
                }
                (host_name(host)?, port)
            }
        };
        let port = match port.strip_prefix(':') {
            Some(digits) => parse_port(digits)?,
            None if port.is_empty() => DEFAULT_PORT,
            None => return Err(Error::Target("only :port may follow an IPv6 address")),
        };
        Ok(Self { user, host, port })
    }

    /// An address from its parts, each checked; `host` may be a bare IPv6
    /// address, as an SSH config writes it.
    pub(super) fn from_parts(user: Option<String>, host: &str, port: u16) -> Result<Self> {
        let host = match host.parse::<Ipv6Addr>() {
            Ok(address) => address.to_string(),
            Err(_) => host_name(host)?,
        };
        Ok(Self { user, host, port })
    }

    /// The account, when it is known.
    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    /// The host name or address, without brackets.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port, 22 when none was written.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The shortest text that reads back as this address.
    pub fn text(&self) -> String {
        let mut text = String::new();
        if let Some(user) = &self.user {
            text.push_str(user);
            text.push('@');
        }
        if self.host.contains(':') {
            text.push('[');
            text.push_str(&self.host);
            text.push(']');
        } else {
            text.push_str(&self.host);
        }
        if self.port != DEFAULT_PORT {
            text.push(':');
            text.push_str(&self.port.to_string());
        }
        text
    }

    /// The same place with the account `user`.
    pub fn with_user(&self, user: &str) -> Result<Self> {
        Ok(Self {
            user: Some(checked_user(user)?),
            host: self.host.clone(),
            port: self.port,
        })
    }

    /// The target to save, once the account is known.
    pub fn target(&self) -> Option<SshTarget> {
        Some(SshTarget {
            user: self.user.clone()?,
            host: self.host.clone(),
            port: self.port,
        })
    }

    /// Whether both lead to the same server, whatever the account.
    pub fn same_place(&self, other: &Self) -> bool {
        self.port == other.port && self.host == other.host
    }

    /// The address itself, when the host is not a name.
    pub(super) fn ip(&self) -> Option<IpAddr> {
        self.host.parse().ok()
    }

    /// The name `known_hosts` keeps the key under.
    pub(super) fn pin_name(&self) -> String {
        if self.port == DEFAULT_PORT {
            self.host.clone()
        } else {
            format!("[{}]:{}", self.host, self.port)
        }
    }
}

/// `user` as an account name: visible ASCII without `@`, `:` or a comma, and
/// not something `ssh` could read as an option.
pub(super) fn checked_user(user: &str) -> Result<String> {
    if user.is_empty() {
        return Err(Error::Target("write the user first, as in user@host"));
    }
    if user.len() > MAX_USER_BYTES {
        return Err(Error::Target("the user name is too long"));
    }
    if user.starts_with('-') {
        return Err(Error::Target("a user name cannot start with -"));
    }
    if !user
        .bytes()
        .all(|b| b.is_ascii_graphic() && !matches!(b, b'@' | b':' | b','))
    {
        return Err(Error::Target("the user name has characters ssh cannot use"));
    }
    Ok(user.to_owned())
}

/// `host` as a DNS name or IPv4 address, in its one spelling. A name for a
/// pinned key follows the same rule.
pub(super) fn host_name(host: &str) -> Result<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() {
        return Err(Error::Target("it has no host"));
    }
    if !host.is_ascii() {
        return Err(Error::Target("write this host name in its xn-- form"));
    }
    if host.len() > MAX_HOST_BYTES {
        return Err(Error::Target("the host name is too long"));
    }
    let fits = |label: &str| {
        (1..=MAX_LABEL_BYTES).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if !host.split('.').all(fits) {
        return Err(Error::Target(
            "a host name has letters, digits, - and . only",
        ));
    }
    Ok(host.to_ascii_lowercase())
}

/// A decimal port from 1 to 65535.
pub(super) fn parse_port(digits: &str) -> Result<u16> {
    Some(digits)
        .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|digits| digits.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .ok_or(Error::Target("the port is a number from 1 to 65535"))
}

/// Whether `host` always means the computer that looks it up.
pub(super) fn is_loopback(host: &str) -> bool {
    match host.parse::<IpAddr>().map(|address| address.to_canonical()) {
        Ok(address) => address.is_loopback() || address.is_unspecified(),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}
