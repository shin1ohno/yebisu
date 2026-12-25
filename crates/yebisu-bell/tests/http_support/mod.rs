//! A hub with a small but real origin behind it, and devices with real keys.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod client;
pub mod device;
pub mod origin;

pub use client::{Client, Reply};
pub use device::Phone;
pub use origin::Origin;

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;
use yebisu_bell::{
    clock::{Clock, SharedClock, SystemClock},
    devices::Devices,
    http::{Limits, Options, Server},
    hub::{Hub, HubEvent, HubRecord, Written},
};
use yebisu_bell_core::{id::HostId, record::Event};

/// The real clocks, which a test can push forward or stop.
pub struct TestClock {
    real: SharedClock,
    ahead: AtomicU64,
    /// Both clocks at the moment they were stopped.
    stopped: Mutex<Option<(u64, u64)>>,
}

impl TestClock {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            real: SystemClock::shared(),
            ahead: AtomicU64::new(0),
            stopped: Mutex::new(None),
        })
    }

    pub fn advance(&self, by: Duration) {
        let by = u64::try_from(by.as_millis()).unwrap();
        self.ahead.fetch_add(by, Ordering::SeqCst);
    }

    /// From now on only [`TestClock::advance`] moves it, so a slow machine
    /// changes nothing about a test that counts.
    pub fn stop(&self) {
        *self.stopped.lock().unwrap() = Some((self.real.wall_ms(), self.real.mono_ms()));
    }

    fn now(&self) -> (u64, u64) {
        let stopped = *self.stopped.lock().unwrap();
        let ahead = self.ahead.load(Ordering::SeqCst);
        let (wall, mono) = stopped.unwrap_or_else(|| (self.real.wall_ms(), self.real.mono_ms()));
        (wall + ahead, mono + ahead)
    }
}

impl Clock for TestClock {
    fn wall_ms(&self) -> u64 {
        self.now().0
    }

    fn mono_ms(&self) -> u64 {
        self.now().1
    }
}

/// The record as the hub wrote it. It can be told to fail like a full disk.
#[derive(Default)]
pub struct Record {
    lines: Mutex<Vec<Event>>,
    pub full: AtomicBool,
}

impl Record {
    pub fn lines(&self) -> Vec<Event> {
        self.lines.lock().unwrap().clone()
    }
}

impl HubRecord for Record {
    fn write(&self, events: Vec<Event>) -> Written<'_> {
        Box::pin(async move {
            tokio::task::yield_now().await;
            if self.full.load(Ordering::SeqCst) {
                return Err(yebisu_bell::Error::Stopped("the record"));
            }
            self.lines.lock().unwrap().extend(events);
            Ok(())
        })
    }
}

pub struct Rig {
    pub server: Server,
    pub hub: Hub,
    pub devices: Arc<Devices>,
    pub record: Arc<Record>,
    pub clock: Arc<TestClock>,
    pub origin: Origin,
    pub client: Client,
    pub events: mpsc::Receiver<HubEvent>,
}

pub const HOST: HostId = HostId::from_bytes([7; 32]);

/// Limits that do not get in the way; the tests about limits set their own.
pub fn roomy() -> Limits {
    let mut limits = Limits::default();
    limits.auth.claims.burst = 1_000;
    limits.auth.challenges.burst = 1_000;
    limits.auth.unsigned.burst = 1_000;
    limits
}

impl Rig {
    pub async fn start(state: &Path) -> Self {
        Self::with(state, roomy()).await
    }

    pub async fn with(state: &Path, limits: Limits) -> Self {
        let listen = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        Self::listening(state, limits, listen).await
    }

    pub async fn listening(state: &Path, limits: Limits, listen: SocketAddr) -> Self {
        let devices = Arc::new(Devices::load(state).unwrap());
        let clock = TestClock::new();
        let record = Arc::new(Record::default());
        let (hub, events) = Hub::new(HOST, devices.roster(), record.clone(), clock.clone());
        let roster = devices.roster();
        let origin = Origin::recording(&hub, HOST, "pro-dev", roster, record.clone()).await;
        let server = Server::start(Options {
            state_dir: state.to_owned(),
            listen,
            hub: hub.clone(),
            devices: devices.clone(),
            record: record.clone(),
            clock: clock.clone(),
            limits,
            extra: axum::Router::new(),
        })
        .await
        .unwrap();
        // A wildcard is not an address to dial.
        let port = server.address().port();
        let dial = match server.address().ip() {
            ip if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
            ip => ip,
        };
        let client = Client::new(SocketAddr::new(dial, port), server.fingerprint());
        Self {
            server,
            hub,
            devices,
            record,
            clock,
            origin,
            client,
            events,
        }
    }

    /// Pairs a new phone the way a person does.
    pub async fn phone(&self, seed: u8) -> Phone {
        let mut phone = Phone::new(seed, self.client.clone());
        phone.pair(&self.server).await;
        phone
    }

    /// A paired phone with a session.
    pub async fn signed_in(&self, seed: u8) -> Phone {
        let mut phone = self.phone(seed).await;
        phone.sign_in().await;
        phone
    }
}

/// Waits for something another task does.
pub async fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never happened: {what}");
}

/// A directory that may be a state directory: nobody else may enter it.
pub fn private_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        // The system's own folder is too long for a socket's address on macOS.
        .tempdir_in("/tmp")
        .unwrap()
}
