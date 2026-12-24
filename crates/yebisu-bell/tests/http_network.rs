//! The host moves to another network while the server runs.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{Client, Rig, eventually, roomy};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use yebisu_bell::http::{Network, Options, Server};

/// Interfaces that a test can change, and how often they were looked at.
#[derive(Clone, Default)]
struct Interfaces {
    now: Arc<Mutex<Vec<(String, IpAddr)>>>,
    looks: Arc<AtomicUsize>,
}

impl Interfaces {
    fn set(&self, addresses: &[[u8; 4]]) {
        *self.now.lock().unwrap() = addresses
            .iter()
            .map(|address| ("eth0".to_owned(), IpAddr::from(*address)))
            .collect();
    }

    /// Waits for whole rounds that began after this call.
    async fn rounds(&self) {
        let before = self.looks.load(Ordering::SeqCst);
        eventually("it looks again", || {
            self.looks.load(Ordering::SeqCst) > before + 2
        })
        .await;
    }

    fn network(&self) -> Network {
        let interfaces = self.clone();
        Network {
            look: Arc::new(move || {
                interfaces.looks.fetch_add(1, Ordering::SeqCst);
                interfaces.now.lock().unwrap().clone()
            }),
            every: Duration::from_millis(20),
        }
    }
}

async fn serve(rig: &Rig, state: &Path, interfaces: &Interfaces) -> Server {
    let options = Options {
        state_dir: state.to_owned(),
        listen: (Ipv4Addr::UNSPECIFIED, 0).into(),
        hub: rig.hub.clone(),
        devices: rig.devices.clone(),
        record: rig.record.clone(),
        clock: rig.clock.clone(),
        limits: roomy(),
        extra: axum::Router::new(),
    };
    Server::start_in(options, interfaces.network())
        .await
        .unwrap()
}

fn lists(server: &Server, address: &str) -> bool {
    let url = format!("https://{address}:{}", server.address().port());
    server.addresses().borrow().contains(&url)
}

fn dial(server: &Server, address: [u8; 4]) -> Client {
    let address = SocketAddr::new(address.into(), server.address().port());
    Client::new(address, server.fingerprint())
}

/// Every address of 127.0.0.0/8 is this host's on Linux, so one of them can play
/// the new address and really be dialled.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_new_address_is_given_out_and_has_a_certificate() {
    let (state, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let rig = Rig::start(state.path()).await;
    let interfaces = Interfaces::default();
    interfaces.set(&[[10, 1, 2, 3]]);
    let server = serve(&rig, other.path(), &interfaces).await;
    assert!(lists(&server, "10.1.2.3"));
    let new = dial(&server, [127, 0, 0, 9]);
    assert!(new.connect().await.is_err(), "no certificate for it yet");

    let mut addresses = server.addresses();
    interfaces.set(&[[10, 9, 9, 9], [127, 0, 0, 9]]);
    let changed = tokio::time::timeout(Duration::from_secs(10), addresses.changed());
    changed.await.unwrap().unwrap();
    assert!(lists(&server, "10.9.9.9") && !lists(&server, "10.1.2.3"));
    new.send("GET", "/v1/ping", None, b"").await.ok();
    // The code for a new device names the address of today.
    let code = server.start_pairing(None).unwrap();
    assert!(code.link.starts_with("https://10.9.9.9:"), "{}", code.link);
}

/// The disk refuses the new certificate. The old address keeps its own, the new
/// one is not given out, and a later round makes up for it.
#[tokio::test]
async fn a_round_that_fails_changes_nothing_and_is_made_up_for() {
    let (state, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let rig = Rig::start(state.path()).await;
    let interfaces = Interfaces::default();
    interfaces.set(&[[10, 1, 2, 3]]);
    let server = serve(&rig, other.path(), &interfaces).await;
    let client = dial(&server, [127, 0, 0, 1]);
    let (tls, aside) = (other.path().join("tls"), other.path().join("aside"));
    std::fs::rename(&tls, &aside).unwrap();
    std::fs::write(&tls, "not a directory").unwrap();

    interfaces.set(&[[10, 9, 9, 9]]);
    interfaces.rounds().await;
    assert!(lists(&server, "10.1.2.3") && !lists(&server, "10.9.9.9"));
    client.send("GET", "/v1/ping", None, b"").await.ok();

    std::fs::remove_file(&tls).unwrap();
    std::fs::rename(&aside, &tls).unwrap();
    eventually("the new address is there", || lists(&server, "10.9.9.9")).await;
    client.send("GET", "/v1/ping", None, b"").await.ok();
}
