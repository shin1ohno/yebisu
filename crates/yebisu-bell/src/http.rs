//! The phone-facing server of the hub (docs/bell-contract.md, "Phone-facing
//! API") and what the person at the hub does with it: pair and revoke.
//!
//! - [`listener`]: connections, their limits and TLS;
//! - [`app`]: the routes, sessions, and what every handler shares;
//! - [`devices`]: pairing, signing in, push registration, unpairing;
//! - [`questions`]: state, evidence, answers and receipts;
//! - [`terminal`]: screens and typing;
//! - [`reply`]: the one shape of every refusal; [`fit`]: cutting to size.
//!
//! Nothing of a request is logged anywhere, bodies least of all.

mod app;
mod devices;
mod fit;
mod listener;
mod questions;
mod reply;
mod terminal;

pub use listener::Peer;

use crate::{
    Error, Result, addresses,
    auth::{self, Auth, PairingCode, Stage},
    clock::SharedClock,
    devices::Devices,
    hub::{Hub, SharedRecord},
    tls,
};
use app::App;
use axum::Router;
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::{sync::watch, task::JoinHandle};
use yebisu_bell_core::id::DeviceId;

/// How often the interfaces are looked at: a new network, or a certificate
/// near its end.
const REFRESH: Duration = Duration::from_secs(30);
/// How often an open pairing is checked for its end.
const PAIRING_TICK: Duration = Duration::from_millis(500);

/// How much one client gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub auth: auth::Limits,
    /// Connections open at once.
    pub connections: usize,
    /// Connections one address may have open. A device keeps a few; many
    /// containers or a proxy may share one address.
    pub connections_per_address: usize,
    pub handshake: Duration,
    /// To send a request head, and to stay quiet between two requests.
    pub head: Duration,
    /// To send a request body.
    pub body: Duration,
    /// Without any progress while a reply is sent.
    pub write: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            auth: auth::Limits::default(),
            connections: 256,
            connections_per_address: 96,
            handshake: Duration::from_secs(10),
            head: Duration::from_secs(20),
            body: Duration::from_secs(10),
            write: Duration::from_secs(20),
        }
    }
}

/// What the server is made of. The hub and the devices exist before it, because
/// the origin needs the roster first.
pub struct Options {
    pub state_dir: PathBuf,
    pub listen: SocketAddr,
    pub hub: Hub,
    pub devices: Arc<Devices>,
    pub record: SharedRecord,
    pub clock: SharedClock,
    pub limits: Limits,
    /// Further routes on the same port, such as the one for linked hosts.
    /// They authenticate their own callers; [`Peer`] says where one comes from.
    pub extra: Router,
}

/// The running server. Dropping it closes every connection.
pub struct Server {
    app: Arc<App>,
    address: SocketAddr,
    fingerprint: [u8; 32],
    tasks: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Server")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl Server {
    /// Creates or loads the certificates, listens, and serves in the background.
    pub async fn start(options: Options) -> Result<Self> {
        let tcp = listener::bind(options.listen).map_err(|source| Error::Listen {
            address: options.listen,
            source,
        })?;
        let address = tcp.local_addr().map_err(|source| Error::Listen {
            address: options.listen,
            source,
        })?;
        let state_dir = options.state_dir;
        let (authority, resolver, urls) = blocking(move || {
            let authority = tls::Authority::load_or_create(&state_dir)?;
            let (names, urls) = reachable(address);
            let resolver = tls::Resolver::issue(&authority, names, SystemTime::now())?;
            Ok((authority, Arc::new(resolver), urls))
        })
        .await?;
        let fingerprint = authority.fingerprint();
        let (sender, addresses) = watch::channel(Arc::new(urls));
        let app = Arc::new(App {
            auth: Auth::new(
                options.hub.host(),
                options.devices.roster(),
                options.clock.clone(),
                options.limits.auth,
            ),
            hub: options.hub,
            devices: options.devices,
            record: options.record,
            clock: options.clock,
            addresses,
            limits: options.limits,
        });
        let front = listener::Front {
            tcp,
            config: Arc::new(tls::server_config(Arc::clone(&resolver))?),
            resolver: Arc::clone(&resolver),
            router: app::router(Arc::clone(&app), options.extra),
            limits: options.limits,
        };
        let tasks = vec![
            tokio::spawn(front.run()),
            tokio::spawn(refresh(authority, resolver, address, sender)),
        ];
        Ok(Self {
            app,
            address,
            fingerprint,
            tasks,
        })
    }

    /// Where it listens, with the port the system chose when none was given.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// SHA-256 of the certificate authority: what devices and linked hosts pin.
    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    /// `https://` addresses of this server, best first; changes with the network.
    pub fn addresses(&self) -> watch::Receiver<Arc<Vec<String>>> {
        self.app.addresses.clone()
    }

    /// Opens a pairing for one minute and returns the code to show. An older
    /// code stops working. `address` picks another of [`Server::addresses`],
    /// for a device that is not in the tailnet yet.
    pub fn start_pairing(&self, address: Option<&str>) -> Result<PairingCode> {
        let addresses = self.app.addresses.borrow().clone();
        let address = match address {
            Some(wanted) => addresses.iter().find(|known| *known == wanted),
            None => addresses.first(),
        }
        .ok_or(auth::Error::NoAddress)?;
        let fingerprint: String = self
            .fingerprint
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let token = self.app.auth.open_pairing()?;
        let code = PairingCode::new(address, &token, &fingerprint)?;
        let app = Arc::clone(&self.app);
        tokio::spawn(async move {
            // Tells the person at the hub about the end of a code nobody used.
            while app.auth.expire_pairing() {
                tokio::time::sleep(PAIRING_TICK).await;
            }
        });
        Ok(code)
    }

    /// Where the pairing stands. [`Stage::Claimed`] asks for the person's answer.
    pub fn pairing(&self) -> watch::Receiver<Stage> {
        self.app.auth.stage()
    }

    /// The person confirms the six digits the device shows. Wrong digits deny
    /// the pairing. On return the device is stored and recorded.
    pub async fn approve(&self, code: &str) -> Result<DeviceId> {
        let claimant = self.app.auth.accept_pairing(code)?;
        let app = Arc::clone(&self.app);
        // A task of its own: once accepted, the pairing must come to its end
        // even if whoever asked goes away.
        tokio::spawn(async move {
            let stored = app.store(claimant.into_device(None)).await;
            app.auth.settle_pairing(stored.as_ref().ok().copied());
            stored
        })
        .await
        .map_err(|_| Error::Stopped("the pairing task"))?
    }

    /// Denies the device that waits, and voids a code nobody has used yet.
    pub fn deny(&self) {
        self.app.auth.close_pairing();
    }

    /// Ends every right of `device` and of the watches it enrolled: its
    /// sessions, long polls, pushes and answers, before the first wait. Returns
    /// who was revoked. After an error the revocation stands in this process,
    /// but may not survive a restart.
    pub async fn revoke(&self, device: &DeviceId) -> Result<Vec<DeviceId>> {
        self.app.revoke(device).await
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Error::Stopped("a blocking task"))?
}

/// The names for the certificates and the addresses to give out. Blocking.
fn reachable(listen: SocketAddr) -> (tls::Names, Vec<String>) {
    let interfaces = addresses::interfaces();
    let ips = interfaces.iter().map(|(_, ip)| *ip);
    let names = tls::Names::new(ips, tls::host_name().as_deref());
    let ranked = addresses::rank(&interfaces, listen.ip());
    let local = names.dns.iter().find(|name| name.ends_with(".local"));
    let urls = addresses::urls(&ranked, local.map(String::as_str), listen.port());
    (names, urls)
}

async fn refresh(
    authority: tls::Authority,
    resolver: Arc<tls::Resolver>,
    listen: SocketAddr,
    addresses: watch::Sender<Arc<Vec<String>>>,
) {
    let authority = Arc::new(authority);
    loop {
        tokio::time::sleep(REFRESH).await;
        let (authority, resolver) = (Arc::clone(&authority), Arc::clone(&resolver));
        let urls = blocking(move || {
            let (names, urls) = reachable(listen);
            // An address is only given out once it has a certificate.
            resolver.refresh(&authority, &names, SystemTime::now())?;
            Ok(urls)
        })
        .await;
        // A failure keeps the old certificates and addresses; the next round
        // tries again.
        if let Ok(urls) = urls {
            addresses.send_if_modified(|current| {
                let changed = **current != urls;
                if changed {
                    *current = Arc::new(urls);
                }
                changed
            });
        }
    }
}
