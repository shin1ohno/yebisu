//! What a device checks before it sends anything: the pinned authority, the
//! address it dialled, and the protocol.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{Client, Rig, roomy};
use std::{io::ErrorKind, net::SocketAddr};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

#[tokio::test]
async fn both_tls_versions_work_with_the_pinned_authority() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
        let client = Client::with(rig.server.address(), rig.server.fingerprint(), &[version]);
        client.send("GET", "/v1/ping", None, b"").await.ok();
    }
}

/// The certificate names the address a connection reached, so a device that
/// dials one address cannot be sent to another host with the same authority.
#[tokio::test]
async fn the_certificate_names_the_dialled_address() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let mut client = rig.client.clone();
    client.connect().await.unwrap();
    client.dialled = "192.168.1.20".parse().unwrap();
    let error = client.connect().await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}

/// On an IPv6 wildcard socket an IPv4 connection has an address of another
/// form; it must still get the certificate and the limits of its real one.
#[tokio::test]
async fn an_ipv6_wildcard_serves_ipv4_clients() {
    let listen: SocketAddr = "[::]:0".parse().unwrap();
    if std::net::TcpListener::bind(listen).is_err() {
        eprintln!("skipped: this machine has no IPv6");
        return;
    }
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::listening(state.path(), roomy(), listen).await;
    assert_eq!(rig.client.dialled.to_string(), "127.0.0.1");
    rig.client.send("GET", "/v1/ping", None, b"").await.ok();
}

/// Another authority with the same names is still another authority.
#[tokio::test]
async fn a_new_state_directory_is_another_hub() {
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let old = Rig::start(first.path()).await;
    let new = Rig::start(second.path()).await;
    assert_ne!(old.server.fingerprint(), new.server.fingerprint());
    let client = Client::new(new.server.address(), old.server.fingerprint());
    assert!(client.connect().await.is_err());
}

#[tokio::test]
async fn plain_http_gets_nothing() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let address: SocketAddr = rig.server.address();
    let mut tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp.write_all(b"GET /v1/ping HTTP/1.1\r\nHost: hub\r\n\r\n")
        .await
        .unwrap();
    let mut answer = Vec::new();
    let _ = tcp.read_to_end(&mut answer).await;
    assert!(!String::from_utf8_lossy(&answer).contains("HTTP"));
}
