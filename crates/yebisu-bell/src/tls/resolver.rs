//! One certificate per address, kept across restarts, so moving to another LAN
//! leaves the Tailscale one untouched. Local names have a certificate of their own.

use super::{Authority, Names, Result, authority::LEAF_LIFETIME};
use rustls::{
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use std::{
    collections::BTreeMap,
    net::IpAddr,
    sync::{Arc, PoisonError, RwLock},
    time::{Duration, SystemTime},
};

/// How long before expiry an issued leaf is replaced.
const RENEW_BEFORE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The certificates the server presents. Handshakes read them; only
/// [`Resolver::refresh`] replaces them.
#[derive(Debug)]
pub struct Resolver {
    current: RwLock<Current>,
    addresses: RwLock<BTreeMap<IpAddr, Current>>,
}

#[derive(Clone, Debug)]
struct Current {
    key: Arc<CertifiedKey>,
    expires: SystemTime,
    names: Names,
}

impl Resolver {
    /// Loads the certificates saved for these addresses, issuing only those
    /// missing or near expiry. Blocking.
    pub fn issue(authority: &Authority, names: Names, now: SystemTime) -> Result<Self> {
        let addresses = address_keys(authority, &names, &BTreeMap::new(), now)?;
        let names = dns_names(&names);
        let stored = authority.stored(None).map(Current::from);
        let current = match stored {
            Some(stored) if !stored.needs_reissue(&names, now) => stored,
            _ => Current::issue(authority, names, now, None)?,
        };
        Ok(Self {
            current: RwLock::new(current),
            addresses: RwLock::new(addresses),
        })
    }

    /// Adds or renews certificates for current addresses, independently. Retired
    /// addresses leave memory but keep their files for a later return. The live
    /// map is bounded by local interfaces; handshakes never generate certificates.
    /// Returns whether anything changed. Blocking.
    pub fn refresh(&self, authority: &Authority, names: &Names, now: SystemTime) -> Result<bool> {
        let old = self
            .addresses
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let next = address_keys(authority, names, &old, now)?;
        let changed = next.iter().any(|(ip, current)| {
            old.get(ip)
                .is_none_or(|old| !Arc::ptr_eq(&old.key, &current.key))
        });
        drop(old);
        let names = dns_names(names);
        let renew_dns = self.read().needs_reissue(&names, now);
        let dns = if renew_dns {
            Some(Current::issue(authority, names, now, None)?)
        } else {
            None
        };
        // Prepare and persist all replacements before publishing any of them.
        if let Some(dns) = dns {
            *self.current.write().unwrap_or_else(PoisonError::into_inner) = dns;
        }
        *self
            .addresses
            .write()
            .unwrap_or_else(PoisonError::into_inner) = next;
        Ok(changed || renew_dns)
    }

    /// The certificate for local names.
    pub fn current(&self) -> Arc<CertifiedKey> {
        Arc::clone(&self.read().key)
    }

    /// What a connection that reached local `address` presents.
    pub fn at(self: &Arc<Self>, address: IpAddr) -> Arc<dyn ResolvesServerCert> {
        Arc::new(AddressResolver {
            resolver: Arc::clone(self),
            address: address.to_canonical(),
        })
    }

    pub fn current_for(&self, address: IpAddr) -> Option<Arc<CertifiedKey>> {
        self.addresses
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&address.to_canonical())
            .map(|current| Arc::clone(&current.key))
    }

    /// The certificate a handshake on local `address` presents. A client
    /// that sent a name gets the DNS leaf; one that did not gets the leaf
    /// for the address it reached, or the DNS leaf when that address has
    /// none. The latter is a link-local IPv6 address reached through
    /// `HOST.local`: iOS resolves it there and sends no SNI for `.local`,
    /// and refusing the handshake surfaces on the phone as a TLS alert.
    pub(super) fn for_handshake(&self, address: IpAddr, sent_name: bool) -> Arc<CertifiedKey> {
        if sent_name {
            return self.current();
        }
        self.current_for(address).unwrap_or_else(|| self.current())
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, Current> {
        // A panic elsewhere cannot leave `Current` half-written: it is only
        // ever replaced whole.
        self.current.read().unwrap_or_else(PoisonError::into_inner)
    }
}

impl From<super::stored::Stored> for Current {
    fn from(stored: super::stored::Stored) -> Self {
        Self {
            key: stored.key,
            expires: stored.expires,
            names: stored.names,
        }
    }
}

fn dns_names(names: &Names) -> Names {
    Names {
        dns: names.dns.clone(),
        ips: Vec::new(),
    }
}

fn address_keys(
    authority: &Authority,
    names: &Names,
    old: &BTreeMap<IpAddr, Current>,
    now: SystemTime,
) -> Result<BTreeMap<IpAddr, Current>> {
    names
        .ips
        .iter()
        .map(|ip| {
            let ip = ip.to_canonical();
            // The host's names too: a phone that reaches `HOST.local`
            // at this address sends no SNI, so it gets this certificate
            // and checks it against the name it dialled.
            let names = Names {
                ips: vec![ip],
                dns: names.dns.clone(),
            };
            if let Some(current) = old
                .get(&ip)
                .filter(|current| !current.needs_reissue(&names, now))
            {
                return Ok((ip, current.clone()));
            }
            if let Some(current) = authority
                .stored(Some(ip))
                .map(Current::from)
                .filter(|current| !current.needs_reissue(&names, now))
            {
                return Ok((ip, current));
            }
            Ok((ip, Current::issue(authority, names, now, Some(ip))?))
        })
        .collect()
}

#[derive(Debug)]
struct AddressResolver {
    resolver: Arc<Resolver>,
    address: IpAddr,
}

impl ResolvesServerCert for AddressResolver {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(
            self.resolver
                .for_handshake(self.address, hello.server_name().is_some()),
        )
    }
}

impl Current {
    fn issue(
        authority: &Authority,
        names: Names,
        now: SystemTime,
        address: Option<IpAddr>,
    ) -> Result<Self> {
        Ok(Self {
            key: authority.issue(&names, now, address)?,
            expires: now.checked_add(LEAF_LIFETIME).unwrap_or(now),
            names,
        })
    }

    fn needs_reissue(&self, names: &Names, now: SystemTime) -> bool {
        // A name this host no longer has may stay listed: the CA only vouches
        // for private ones.
        !names.ips.iter().all(|ip| self.names.ips.contains(ip))
            || !names.dns.iter().all(|name| self.names.dns.contains(name))
            // `duration_since` fails once `expires` has passed.
            || !self
                .expires
                .duration_since(now)
                .is_ok_and(|left| left >= RENEW_BEFORE)
    }
}

impl ResolvesServerCert for Resolver {
    fn resolve(&self, _client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.current())
    }
}
