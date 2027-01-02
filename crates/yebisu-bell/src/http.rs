//! The phone-facing server of the hub (docs/bell-contract.md, "Phone-facing
//! API") and what the person at the hub does with it: pair and revoke.
//!
//! - [`listener`]: connections, their time limits and TLS;
//! - [`places`]: how many connections there may be, and whose;
//! - [`network`]: this host's addresses and the certificates for them;
//! - [`app`]: the routes, sessions, and what every handler shares;
//! - [`devices`]: pairing, signing in, push registration, unpairing;
//! - [`endorsements`]: one device vouches for another at the linked hosts;
//! - [`questions`]: state, evidence, answers and receipts;
//! - [`terminal`]: screens and typing;
//! - [`strangers`]: the number of envelopes nobody paired had signed;
//! - [`reply`]: the one shape of every refusal; [`fit`]: cutting to size.
//!
//! Nothing of a request is logged anywhere, bodies least of all.

mod app;
mod devices;
mod endorsements;
mod fit;
mod listener;
mod network;
mod places;
mod questions;
mod reply;
mod strangers;
mod terminal;

pub use app::Removal;
pub use listener::Peer;
pub use network::Network;
pub use places::{Guest, Place};
pub(crate) use reply::Refusal;

use crate::{
    Error, Result,
    auth::{self, Auth, PairingCode, Stage},
    clock::SharedClock,
    devices::Devices,
    hub::{Hub, SharedRecord},
    tls,
};
use app::App;
use axum::Router;
use network::Watcher;
use std::{net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};
use tokio::{sync::watch, task::JoinHandle};
use yebisu_bell_core::id::DeviceId;

/// How often an open pairing is checked for its end.
const PAIRING_TICK: Duration = Duration::from_millis(500);

/// How much one client gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub auth: auth::Limits,
    /// Connections open at once. When all are taken, a new one takes the place
    /// of the oldest whose peer has not said who it is; see [`Place`].
    pub connections: usize,
    /// Connections one address may have open; one more is refused. A device
    /// keeps a few; many containers or a proxy may share one address.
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
    /// They authenticate their own callers. [`Peer`] says where one comes from,
    /// and [`Place::prove`] keeps its connection once it has said who it is; both
    /// are extensions of the request.
    pub extra: Router,
}

/// The running server. Dropping it closes every connection, upgraded ones too.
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
        Self::start_in(options, Network::default()).await
    }

    /// [`Server::start`] on a network that somebody else watches.
    pub async fn start_in(options: Options, network: Network) -> Result<Self> {
        let tcp = listener::bind(options.listen).map_err(|source| Error::Listen {
            address: options.listen,
            source,
        })?;
        let address = tcp.local_addr().map_err(|source| Error::Listen {
            address: options.listen,
            source,
        })?;
        let state_dir = options.state_dir;
        let (watcher, fingerprint) = blocking(move || {
            let authority = tls::Authority::load_or_create(&state_dir)?;
            let fingerprint = authority.fingerprint();
            Ok((Watcher::start(network, address, authority)?, fingerprint))
        })
        .await?;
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
            addresses: watcher.urls(),
            limits: options.limits,
            strangers: strangers::Strangers::default(),
            places: places::Places::default(),
            removing: tokio::sync::Mutex::default(),
        });
        let front = listener::Front {
            tcp,
            config: Arc::new(tls::server_config(watcher.resolver())?),
            resolver: watcher.resolver(),
            router: app::router(Arc::clone(&app), options.extra),
            limits: options.limits,
            places: app.places.clone(),
        };
        let (counting, removing) = (Arc::clone(&app), Arc::clone(&app));
        let tasks = vec![
            tokio::spawn(front.run()),
            tokio::spawn(watcher.run()),
            tokio::spawn(async move { counting.strangers.run(&counting.record).await }),
            tokio::spawn(async move { removing.keep_finishing().await }),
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

    /// Writes down what is only counted so far. For the end of the program.
    pub async fn settle(&self) {
        if let Some(line) = self.app.strangers.line() {
            let _ = self.app.record.write(vec![line]).await;
        }
        let _ = self.app.finish_removals().await;
    }

    /// Ends every right of `device` and of the watches it enrolled: its
    /// sessions, long polls, pushes and answers, before the first wait. An error
    /// means that there was nobody to revoke; see [`Removal`] for a full disk.
    pub async fn revoke(&self, device: &DeviceId) -> Result<Removal> {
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
