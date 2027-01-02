//! This host's addresses, which change while the server runs: the names in its
//! certificates and the addresses it gives out follow them.

use super::blocking;
use crate::{Result, addresses, tls};
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::sync::watch;

/// How this host's interfaces are found, by name, and how often. Looking also
/// renews a certificate that is near its end.
#[derive(Clone)]
pub struct Network {
    pub look: Arc<dyn Fn() -> Vec<(String, IpAddr)> + Send + Sync>,
    pub every: Duration,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            look: Arc::new(addresses::interfaces),
            every: Duration::from_secs(30),
        }
    }
}

impl std::fmt::Debug for Network {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Network")
            .field("every", &self.every)
            .finish_non_exhaustive()
    }
}

/// `https://` addresses, best first.
pub(super) type Urls = Arc<Vec<String>>;

/// Keeps certificates and addresses true to the network of this host.
pub(super) struct Watcher {
    network: Network,
    /// Where the server listens.
    listen: SocketAddr,
    authority: Arc<tls::Authority>,
    resolver: Arc<tls::Resolver>,
    urls: watch::Sender<Urls>,
}

impl Watcher {
    /// Issues the first certificates. Blocking.
    pub(super) fn start(
        network: Network,
        listen: SocketAddr,
        authority: tls::Authority,
    ) -> Result<Self> {
        let (names, urls) = reachable(&network, listen);
        let resolver = tls::Resolver::issue(&authority, names, SystemTime::now())?;
        Ok(Self {
            network,
            listen,
            authority: Arc::new(authority),
            resolver: Arc::new(resolver),
            urls: watch::Sender::new(Arc::new(urls)),
        })
    }

    pub(super) fn resolver(&self) -> Arc<tls::Resolver> {
        Arc::clone(&self.resolver)
    }

    pub(super) fn urls(&self) -> watch::Receiver<Urls> {
        self.urls.subscribe()
    }

    pub(super) async fn run(self) {
        loop {
            tokio::time::sleep(self.network.every).await;
            // A failure keeps the old certificates and addresses; the next round
            // tries again.
            if let Ok(urls) = self.round().await {
                self.urls.send_if_modified(|current| {
                    let changed = **current != urls;
                    if changed {
                        *current = Arc::new(urls);
                    }
                    changed
                });
            }
        }
    }

    async fn round(&self) -> Result<Vec<String>> {
        let (network, listen) = (self.network.clone(), self.listen);
        let (authority, resolver) = (Arc::clone(&self.authority), self.resolver());
        blocking(move || {
            let (names, urls) = reachable(&network, listen);
            // An address is only given out once it has a certificate.
            resolver.refresh(&authority, &names, SystemTime::now())?;
            Ok(urls)
        })
        .await
    }
}

/// The names for the certificates and the addresses to give out. Blocking.
fn reachable(network: &Network, listen: SocketAddr) -> (tls::Names, Vec<String>) {
    let interfaces = (network.look)();
    let ips = interfaces.iter().map(|(_, ip)| *ip);
    let names = tls::Names::new(ips, tls::host_name().as_deref());
    let ranked = addresses::rank(&interfaces, listen.ip());
    let local = names.dns.iter().find(|name| name.ends_with(".local"));
    let urls = addresses::urls(&ranked, local.map(String::as_str), listen.port());
    (names, urls)
}
