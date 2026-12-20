//! The real client's own parts (`client.rs`): the start-up read over the
//! bootstrap channel, and the dialer's questions to the watch before a
//! reconnection. The session itself is yebisu-et's, tested there against
//! its fake server.
use super::{
    client::{Dialer, read_id_passkey},
    registry::Guard,
    seam::Watch,
    test_support::FakeRevisions,
};
use crate::hosts::mutants::{self, Mutant};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

const LINE: &[u8] =
    b"etterminal 7.1.1\nIDPASSKEY:Abcdefgh12345678/0123456789abcdefABCDEF0123456789\n";

/// etterminal's side of the bootstrap channel: what it was sent, and what
/// it prints, a piece per read; `None` is a read that times out.
struct Etterminal {
    sent: Arc<Mutex<Vec<u8>>>,
    prints: Vec<Option<Vec<u8>>>,
}

impl Etterminal {
    fn new(prints: Vec<Option<&[u8]>>) -> (Box<Self>, Arc<Mutex<Vec<u8>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let prints = prints
            .into_iter()
            .rev()
            .map(|p| p.map(<[u8]>::to_vec))
            .collect();
        (
            Box::new(Self {
                sent: Arc::clone(&sent),
                prints,
            }),
            sent,
        )
    }
}

impl Read for Etterminal {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.prints.pop() {
            None => Ok(0),
            Some(None) => {
                std::thread::sleep(Duration::from_millis(1));
                self.prints.push(None);
                Err(io::Error::from(io::ErrorKind::TimedOut))
            }
            Some(Some(bytes)) => {
                let count = bytes.len().min(buf.len());
                buf[..count].copy_from_slice(&bytes[..count]);
                if count < bytes.len() {
                    self.prints.push(Some(bytes[count..].to_vec()));
                }
                Ok(count)
            }
        }
    }
}

impl Write for Etterminal {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

#[test]
fn e2a_the_start_up_sends_the_stdin_line_and_reads_the_pair() {
    let (channel, sent) = Etterminal::new(vec![Some(&LINE[..20]), Some(&LINE[20..])]);
    assert!(read_id_passkey(channel, soon()).is_ok());
    assert_eq!(
        *sent.lock().unwrap_or_else(PoisonError::into_inner),
        yebisu_et::bootstrap::STDIN_LINE,
        "the line goes to stdin, never into an argv"
    );
}

#[test]
fn e2a_a_start_up_without_a_valid_pair_fails() {
    for output in [
        &b"etterminal: not found\n"[..],
        b"IDPASSKEY:XXX0000000000000/00000000000000000000000000000000\n",
        b"IDPASSKEY:short/0123456789abcdefABCDEF0123456789\n",
    ] {
        let (channel, _) = Etterminal::new(vec![Some(output)]);
        assert!(
            read_id_passkey(channel, soon()).is_err(),
            "{:?} was accepted",
            String::from_utf8_lossy(output)
        );
    }
}

#[test]
fn e2a_a_silent_etterminal_fails_at_the_deadline() {
    let (channel, _) = Etterminal::new(vec![None]);
    let started = Instant::now();
    let answer = read_id_passkey(channel, Instant::now() + Duration::from_millis(50));
    assert!(answer.is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

fn dialer(host: &str, revisions: &FakeRevisions) -> (Dialer, Arc<Guard>) {
    let guard = Arc::new(Guard::new(host, (2, 2), revisions.reader()));
    let watch: Arc<dyn Watch> = guard.clone();
    let address = SocketAddrV4::new(Ipv4Addr::new(100, 64, 0, 9), 2022);
    (
        Dialer::new(address, watch, Arc::new(OnceLock::new())),
        guard,
    )
}

/// The row: the server closes the link three times; the third close pins
/// the host and the dialer stops reconnecting. Losses the client saw on
/// its own (a timeout, a missed keep-alive) are not cuts.
fn third_close_stops(host: &str) -> Result<(), String> {
    let revisions = FakeRevisions::new((2, 2));
    let (mut dialer, _guard) = dialer(host, &revisions);
    if !dialer.may_dial(0, false) {
        return Err("the first dial was refused".into());
    }
    for losses in 1..=5 {
        if !dialer.may_dial(losses, false) {
            return Err("a timeout counted as a cut".into());
        }
    }
    for losses in 6..=7 {
        if !dialer.may_dial(losses, true) {
            return Err("an early close stopped the session".into());
        }
    }
    if dialer.may_dial(8, true) {
        return Err("the third close was reconnected".into());
    }
    if dialer.may_dial(8, false) {
        return Err("a refused dialer dialed again".into());
    }
    if !super::pinning::pinned(host) {
        return Err("the host is not pinned to SSH".into());
    }
    // The link reports it, so the app's stream ends (review B1).
    if !dialer.refusal().load(std::sync::atomic::Ordering::Acquire) {
        return Err("the refusal is not reported".into());
    }
    Ok(())
}

#[test]
fn e2a_the_third_server_close_pins_the_host_and_stops_the_dialer() {
    assert_eq!(third_close_stops("client-cuts@invalid.test"), Ok(()));
}

#[test]
fn e2a_nc_ignoring_cuts_keeps_reconnecting() {
    assert_eq!(
        mutants::with(Mutant::EtIgnoresCuts, || third_close_stops(
            "client-cuts-nc@invalid.test"
        )),
        Err("the third close was reconnected".into())
    );
}

#[test]
fn e2a_a_revoked_session_is_not_reconnected() {
    let revisions = FakeRevisions::new((2, 2));
    let (mut dialer, _guard) = dialer("client-revoked@invalid.test", &revisions);
    assert!(dialer.may_dial(0, false));
    assert!(dialer.may_dial(1, false));
    // A pin or the device key changed: the trust revision moved on.
    revisions.set(Some((2, 3)));
    assert!(!dialer.may_dial(2, false));
    revisions.set(Some((2, 2)));
    assert!(!dialer.may_dial(3, false), "a refusal is final");
    assert!(
        dialer.refusal().load(std::sync::atomic::Ordering::Acquire),
        "the refusal is not reported"
    );
}
