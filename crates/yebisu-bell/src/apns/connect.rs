//! Opens one HTTP/2 connection to Apple.
//!
//! Adapted from the pinned fork's `crates/sheprd-apns/src/send.rs` (see
//! PROVENANCE.tsv). Added: several addresses are tried side by side, the
//! connection is probed while idle, its limit of streams can be read, and a test
//! server can stand in for Apple.

use crate::{Error, Result};
use http_body_util::Full;
use hyper::{
    body::Bytes,
    client::conn::http2::{self, SendRequest},
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rustls::{ClientConfig, RootCertStore, crypto::ring, pki_types::ServerName};
use sheprd_apns::Host;
use std::{
    future::poll_fn,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::Poll,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpStream, lookup_host},
    task::JoinSet,
};
use tokio_rustls::TlsConnector;

const PORT: u16 = 443;
/// Addresses tried for one connection; Apple's name resolves to a handful.
const MAX_ADDRESSES: usize = 8;

pub(super) type Requests = SendRequest<Full<Bytes>>;

/// One open connection.
pub(super) struct Opened {
    pub(super) requests: Requests,
    /// How many streams the server allows at this moment.
    pub(super) limit: Box<dyn Fn() -> usize + Send + Sync>,
}

/// The limits of one attempt and of the kept connection. Tests shorten them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// One attempt, connecting included.
    pub attempt: Duration,
    /// The head start of one address before the next is tried beside it.
    pub stagger: Duration,
    /// How often an idle connection is probed. A laptop that slept or changed
    /// networks keeps a connection that looks open and carries nothing.
    pub ping_every: Duration,
    pub ping_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            attempt: Duration::from_secs(3),
            stagger: Duration::from_millis(250),
            ping_every: Duration::from_secs(30),
            ping_wait: Duration::from_secs(5),
        }
    }
}

/// Where pushes go: Apple, or for the test runner a server on this machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Endpoint(Option<SocketAddr>);

impl Endpoint {
    pub const fn apple() -> Self {
        Self(None)
    }

    /// A test server, `http://127.0.0.1:PORT`. No other host is accepted: the
    /// provider token and the device tokens would travel there unencrypted.
    pub fn trial(url: &str) -> Result<Self> {
        let address = url.strip_prefix("http://").ok_or(Error::TrialEndpoint)?;
        let address: SocketAddr = address
            .strip_suffix('/')
            .unwrap_or(address)
            .parse()
            .map_err(|_| Error::TrialEndpoint)?;
        let here = address.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST) && address.port() != 0;
        here.then_some(Self(Some(address)))
            .ok_or(Error::TrialEndpoint)
    }

    pub const fn is_trial(self) -> bool {
        self.0.is_some()
    }
}

/// Opens connections. An error is one word for the record.
#[derive(Clone)]
pub(super) struct Dialer {
    endpoint: Endpoint,
    timing: Timing,
    tls: Arc<ClientConfig>,
}

impl Dialer {
    pub(super) fn new(endpoint: Endpoint, timing: Timing) -> Result<Self> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        Ok(Self {
            endpoint,
            timing,
            tls: Arc::new(tls(roots)?),
        })
    }

    pub(super) async fn dial(&self, host: Host) -> Result<Opened, &'static str> {
        if let Some(address) = self.endpoint.0 {
            let tcp = reach(address).await.map_err(|_| "tcp")?;
            return speak(tcp, self.timing).await;
        }
        let addresses: Vec<SocketAddr> = lookup_host((host.name(), PORT))
            .await
            .map_err(|_| "dns")?
            .collect();
        let tcp = race(addresses, self.timing.stagger, reach)
            .await
            .ok_or("tcp")?;
        speak(secure(tcp, self.tls.clone(), host).await?, self.timing).await
    }
}

/// HTTP/2 over TLS 1.2 or later to a host that `roots` vouch for.
///
/// `ring` is marked deprecated only because it has no post-quantum key
/// exchange. The alternative needs a C and assembly toolchain on every host.
/// What matters after today is sealed to the device before TLS.
#[allow(deprecated)]
pub(super) fn tls(roots: RootCertStore) -> Result<ClientConfig> {
    let mut tls = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(Error::Tls)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h2".to_vec()];
    Ok(tls)
}

async fn reach(address: SocketAddr) -> io::Result<TcpStream> {
    let tcp = TcpStream::connect(address).await?;
    // A push is one small write; waiting to fill a packet only delays it.
    tcp.set_nodelay(true)?;
    Ok(tcp)
}

pub(super) async fn secure(
    tcp: TcpStream,
    tls: Arc<ClientConfig>,
    host: Host,
) -> Result<impl AsyncRead + AsyncWrite + Unpin + Send + 'static, &'static str> {
    let name = ServerName::try_from(host.name()).map_err(|_| "tls")?;
    TlsConnector::from(tls)
        .connect(name, tcp)
        .await
        .map_err(|_| "tls")
}

pub(super) async fn speak(
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    timing: Timing,
) -> Result<Opened, &'static str> {
    let (requests, connection) = http2::Builder::new(TokioExecutor::new())
        .timer(TokioTimer::new())
        // Until the server has named its limit. Apple's is one at first, and
        // what is sent above a limit is refused.
        .initial_max_send_streams(1)
        .keep_alive_interval(timing.ping_every)
        .keep_alive_timeout(timing.ping_wait)
        .keep_alive_while_idle(true)
        .handshake(TokioIo::new(io))
        .await
        .map_err(|_| "http2")?;
    let connection = Arc::new(Mutex::new(Some(connection)));
    let running = connection.clone();
    // Ends when either side closes, when a probe stays unanswered, or when the
    // last user of `requests` is gone.
    tokio::spawn(poll_fn(move |context| {
        let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
        let ended = running
            .as_mut()
            .is_none_or(|connection| Pin::new(connection).poll(context).is_ready());
        if ended {
            *running = None;
            return Poll::Ready(());
        }
        Poll::Pending
    }));
    let limit = move || {
        let connection = connection.lock().unwrap_or_else(PoisonError::into_inner);
        connection
            .as_ref()
            .map_or(0, http2::Connection::current_max_send_streams)
    };
    Ok(Opened {
        requests,
        limit: Box::new(limit),
    })
}

/// The first address that answers wins. The next one starts after `stagger`,
/// or at once when one fails, so a black-holed IPv6 route costs a moment and
/// not the whole attempt.
pub(super) async fn race<T, Dialing>(
    addresses: Vec<SocketAddr>,
    stagger: Duration,
    dial: impl Fn(SocketAddr) -> Dialing,
) -> Option<T>
where
    T: Send + 'static,
    Dialing: Future<Output = io::Result<T>> + Send + 'static,
{
    let mut waiting = alternate(addresses).into_iter();
    let mut dials = JoinSet::new();
    loop {
        if let Some(address) = waiting.next() {
            dials.spawn(dial(address));
        }
        let more = waiting.len() > 0;
        tokio::select! {
            done = dials.join_next() => match done {
                Some(Ok(Ok(won))) => return Some(won),
                None if !more => return None,
                _ => {}
            },
            () = tokio::time::sleep(stagger), if more => {}
        }
    }
}

/// IPv6 and IPv4 in turn, each in the resolver's order.
pub(super) fn alternate(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let (six, four): (Vec<_>, Vec<_>) = addresses.into_iter().partition(SocketAddr::is_ipv6);
    let (mut six, mut four) = (six.into_iter(), four.into_iter());
    let mut mixed = Vec::new();
    while mixed.len() < MAX_ADDRESSES {
        let pair = [six.next(), four.next()];
        if pair.iter().all(Option::is_none) {
            break;
        }
        mixed.extend(pair.into_iter().flatten());
    }
    mixed.truncate(MAX_ADDRESSES);
    mixed
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
