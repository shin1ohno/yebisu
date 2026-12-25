//! TLS without DNS: the hub's own certificate authority and the server
//! certificates it issues for the addresses it is reached at.
//!
//! - [`Authority`] is a P-256 CA created once in the state directory and
//!   name-constrained to private addresses and local names, so a stolen key
//!   cannot vouch for public sites. Devices pin its fingerprint at pairing.
//! - [`Names`] lists what this host is reachable as right now.
//! - [`Resolver`] keeps a certificate per address and one for local names, and
//!   picks by the address a connection reached: devices that dial an address
//!   send no server name.
//!
//! Everything here blocks; the server calls it from blocking threads.
//! Adapted from the pinned fork's remote control (see PROVENANCE.tsv).

mod authority;
mod names;
mod resolver;
mod stored;

pub use authority::Authority;
pub(crate) use names::is_private;
pub use names::{Names, host_name};
pub use resolver::Resolver;

use rustls::{
    ServerConfig,
    crypto::{CryptoProvider, ring},
    version,
};
use std::{io, path::PathBuf, sync::Arc};

/// The server speaks HTTP/1.1 only.
const ALPN_HTTP_1_1: &[u8] = b"http/1.1";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("could not create a certificate")]
    Certificate(#[source] rcgen::Error),
    #[error("could not {action} {}", path.display())]
    File {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the certificate authority in {} is unreadable", path.display())]
    InvalidAuthority {
        path: PathBuf,
        #[source]
        source: rcgen::Error,
    },
    #[error("the certificate and key do not form a usable server identity")]
    InvalidIdentity(#[source] rustls::Error),
    /// Every paired device pins this authority, so a new one is never made in
    /// its place without being asked.
    #[error("the key {} of the certificate authority is missing", path.display())]
    MissingKey { path: PathBuf },
    #[error("{} is not valid PEM", path.display())]
    Pem {
        path: PathBuf,
        #[source]
        source: rustls::pki_types::pem::Error,
    },
    #[error("could not configure TLS")]
    ServerConfig(#[source] rustls::Error),
    // keep-sorted end
}

pub type Result<T> = std::result::Result<T, Error>;

/// The cryptography of every TLS connection, to devices and to Apple.
///
/// `ring` is marked deprecated only because it has no post-quantum key
/// exchange. The alternative needs a C and assembly toolchain on every host.
/// What matters after today is sealed to the device before TLS.
#[allow(deprecated)]
pub(crate) fn provider() -> CryptoProvider {
    ring::default_provider()
}

/// What the state directory refused, as an error of this module.
fn file(error: crate::Error) -> Error {
    match error {
        crate::Error::File {
            action,
            path,
            source,
        } => Error::File {
            action,
            path,
            source,
        },
        other => Error::File {
            action: "use",
            path: PathBuf::from(authority::TLS_DIR),
            source: io::Error::other(other),
        },
    }
}

/// TLS 1.2 and 1.3 with ring, no client certificates (devices prove themselves
/// with their own keys), HTTP/1.1, and the certificate `resolver` picks.
pub fn server_config(resolver: Arc<Resolver>) -> Result<ServerConfig> {
    let mut config = ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[&version::TLS13, &version::TLS12])
        .map_err(Error::ServerConfig)?
        .with_no_client_auth()
        .with_cert_resolver(resolver);
    config.alpn_protocols = vec![ALPN_HTTP_1_1.to_vec()];
    Ok(config)
}

#[cfg(test)]
mod tests;
