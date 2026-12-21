//! Review B1 and N1: a session that cannot go on ends the core's stream, so
//! the core ends (sheprd-core-client reads the end as `Error::Lost`) and the
//! redial runs, and the host's next dial is SSH. B1: the session's watch
//! refused a reconnection (a host pinned after repeated cuts, or revoked
//! revisions), where yebisu-et keeps the session waiting for a connection.
//! N1: the session ended on its own error in the foreground.
use super::{
    destination::{Destination, HostEt, Limit},
    registry::{self, Revisions},
    seam::{Bootstrap, Duplex, Start},
    test_support::{FakeClient, FakeLink, FakeRevisions},
    transport::{Carrying, Dialed, Env, Host, dial},
};
use crate::hosts::mutants::{self, Mutant};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::atomic::{AtomicU64, Ordering},
};

const COMMAND: &str = "hc connect space";
const REVISIONS: Revisions = (1, 2);

fn generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 44);
    NEXT.fetch_add(1, Ordering::AcqRel)
}

fn tailnet(_: &Destination) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::new(100, 70, 1, 4),
        22,
    ))])
}

/// Dials `target`, saved with an ET destination, on a pinned host.
fn dial_once(target: &str, client: &FakeClient) -> Result<Dialed<&'static str>, String> {
    let host = Host {
        target,
        et: Destination::parse("pro-dev.tail.ts.net")
            .ok()
            .map(|destination| HostEt {
                destination,
                limit: Limit::Tailscale,
            }),
        jumps: false,
        history_qa: false,
    };
    let revisions = FakeRevisions::new(REVISIONS);
    let client: &dyn Start = client;
    let env = Env {
        client: Some(client),
        resolve: &tailnet,
        revisions: Some(REVISIONS),
        current: revisions.reader(),
    };
    let bootstrap: Bootstrap =
        Box::new(|_: &str| Ok(Box::new(io::Cursor::new(Vec::new())) as Box<dyn Duplex>));
    registry::dialing(generation(), || {
        dial(&host, COMMAND, env, bootstrap, || Ok("ssh stream"))
    })
    .map_err(|error| error.to_string())
}

fn et_stream(target: &str, client: &FakeClient) -> Result<Carrying, String> {
    match dial_once(target, client)? {
        Dialed::Et(stream) => Ok(stream),
        Dialed::Ssh(_) => Err("the first dial was not ET".into()),
    }
}

fn next_dial_is_ssh(target: &str, client: &FakeClient) -> Result<(), String> {
    match dial_once(target, client)? {
        Dialed::Ssh(_) => Ok(()),
        Dialed::Et(_) => Err("the next dial was ET again".into()),
    }
}

/// B1's row: a waiting session reads nothing until its watch refuses a
/// reconnection; then its stream ends, input is refused, and the next dial
/// is SSH.
fn refusal_falls_back(target: &str) -> Result<(), String> {
    let link = FakeLink::new(true);
    let client = FakeClient::new(link.clone(), false);
    let mut stream = et_stream(target, &client)?;
    let mut bytes = [0_u8; 16];
    match stream.read(&mut bytes) {
        Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
        _ => return Err("a waiting session's stream did not wait".into()),
    }
    // yebisu-et's stream keeps waiting (the fake does too): only the link
    // tells.
    link.refused.store(true, Ordering::Release);
    if !matches!(stream.read(&mut bytes), Ok(0)) {
        return Err("the stream outlived the refusal".into());
    }
    if stream.write(b"ls\r").is_ok() {
        return Err("input went into a session that will not reconnect".into());
    }
    drop(stream);
    next_dial_is_ssh(target, &client)
}

#[test]
fn b1_a_refused_reconnection_ends_the_stream_and_the_next_dial_is_ssh() {
    assert_eq!(refusal_falls_back("b1-refused@invalid.test"), Ok(()));
}

#[test]
fn b1_nc_keeping_a_refused_session_open_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::EtRefusalKept, || refusal_falls_back(
            "b1-refused-nc@invalid.test"
        )),
        Err("the stream outlived the refusal".into())
    );
}

/// N1's row: the session ends on its own error while the core reads it
/// (the fake stream then reads its end, as yebisu-et's does).
fn failure_falls_back(target: &str) -> Result<(), String> {
    let link = FakeLink::new(true);
    let client = FakeClient::new(link.clone(), false);
    let mut stream = et_stream(target, &client)?;
    link.failed.store(true, Ordering::Release);
    let mut bytes = [0_u8; 16];
    if !matches!(stream.read(&mut bytes), Ok(0)) {
        return Err("the ended session's stream did not end".into());
    }
    drop(stream);
    next_dial_is_ssh(target, &client)
}

#[test]
fn n1_a_session_that_ended_on_its_error_makes_the_next_dial_ssh() {
    assert_eq!(failure_falls_back("n1-failed@invalid.test"), Ok(()));
}

#[test]
fn n1_nc_leaving_the_host_on_et_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::EtFailureNotLost, || failure_falls_back(
            "n1-failed-nc@invalid.test"
        )),
        Err("the next dial was ET again".into())
    );
}

#[test]
fn n1_a_session_the_app_ends_leaves_the_next_dial_on_et() {
    let client = FakeClient::new(FakeLink::new(true), false);
    let target = "n1-ended-by-app@invalid.test";
    let Ok(mut stream) = et_stream(target, &client) else {
        panic!("the first dial was not ET");
    };
    let mut bytes = [0_u8; 16];
    assert!(stream.read(&mut bytes).is_err(), "a waiting session read");
    // A switch or the view's end: the core lets the stream go.
    drop(stream);
    assert!(
        matches!(dial_once(target, &client), Ok(Dialed::Et(_))),
        "a session the app ended itself sent the host to SSH"
    );
}
