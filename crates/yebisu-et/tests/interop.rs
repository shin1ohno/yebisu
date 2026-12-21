//! E1d: the client against a real etserver 7.1.1 (CI's et-interop job runs
//! these through scripts/et-interop.sh; they are ignored elsewhere). Every
//! session is a pipe session started by the crate's bootstrap command, with
//! the production clocks.
//!
//! - All 256 byte values cross both ways unchanged.
//! - After a FIN cut, and after a silent drop that only the keep-alive
//!   notices, the session resumes with nothing lost, repeated or reordered:
//!   etserver's catchup returns what it sent into the dead link, and the
//!   client's backup returns what it sent there.
//! - A wrong passkey for a live session's id is refused, and the session that
//!   holds the right one goes on untouched.

#[path = "support/etserver.rs"]
mod etserver;

use std::io::Write;
use std::time::Duration;

use etserver::{
    LIMIT, Relay, TestResult, bootstrap, counter, dial_to, eventually, exact_count, lines_of, open,
    read_to_end, read_until,
};
use yebisu_et::Error;
use yebisu_et::proto::ConnectStatus;
use yebisu_et::secret::Passkey;
use yebisu_et::session::Status;

/// Every byte value: ascending, descending, and in a third order.
fn all_byte_values() -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..=u8::MAX).collect();
    bytes.extend((0..=u8::MAX).rev());
    bytes.extend((0..=u8::MAX).map(|value| value.wrapping_mul(167).wrapping_add(13)));
    bytes
}

#[test]
#[ignore = "needs etserver 7.1.1: scripts/et-interop.sh runs it in CI"]
fn all_256_byte_values_cross_both_ways() -> TestResult {
    let server = etserver::etserver()?;
    let credentials = bootstrap()?;
    let sent = all_byte_values();
    // `head -c` echoes exactly what it reads, then exits 0.
    let command = format!("head -c {}", sent.len());
    let (mut stream, handle) = open(
        &credentials,
        credentials.passkey()?,
        &command,
        dial_to(server),
    )?;
    stream.write_all(&sent)?;
    let echoed = read_to_end(&mut stream)?;
    assert_eq!(echoed.len(), sent.len(), "{:?}", handle.reason());
    let wrong: Vec<usize> = (0..sent.len())
        .filter(|index| echoed.get(*index) != sent.get(*index))
        .collect();
    assert!(wrong.is_empty(), "bytes changed at offsets {wrong:?}");
    for value in 0..=u8::MAX {
        assert!(echoed.contains(&value), "byte {value:#04x} never came back");
    }
    assert_eq!(handle.exit_status(), Some(0));
    assert_eq!(handle.losses(), 0);
    Ok(())
}

#[test]
#[ignore = "needs etserver 7.1.1: scripts/et-interop.sh runs it in CI"]
fn output_sent_into_a_silent_link_comes_back_in_the_catchup() -> TestResult {
    const LABEL: &str = "yebisu-et-silent-out";
    const COUNT: u32 = 200;
    let relay = Relay::start(etserver::etserver()?)?;
    let credentials = bootstrap()?;
    let (mut stream, handle) = open(
        &credentials,
        credentials.passkey()?,
        &counter(LABEL, COUNT, "0.1"),
        relay.dial(),
    )?;
    let mut output = read_until(&mut stream, |read| lines_of(read) >= 20)?;
    assert_eq!(handle.losses(), 0);
    relay.silence();
    // Only the missed keep-alive tells the client: the link sends no FIN.
    assert!(
        eventually(LIMIT, || handle.losses() >= 1),
        "the client never noticed the silent link"
    );
    output.extend(read_to_end(&mut stream)?);
    exact_count(&output, LABEL, COUNT)?;
    assert!(
        relay.dropped_down() > 0,
        "etserver sent nothing into the dead link, so its catchup carried nothing"
    );
    assert!(relay.accepted() >= 2);
    assert_eq!(handle.exit_status(), Some(0));
    Ok(())
}

#[test]
#[ignore = "needs etserver 7.1.1: scripts/et-interop.sh runs it in CI"]
fn input_sent_into_a_silent_link_is_resent_from_the_backup() -> TestResult {
    let relay = Relay::start(etserver::etserver()?)?;
    let credentials = bootstrap()?;
    let sent = all_byte_values().repeat(8);
    let (first, second) = sent.split_at(sent.len() / 2);
    // One byte per read and write: head would hold the first half in its stdio
    // buffer until it exits, and a larger dd block counts a short read from
    // the pipe as a whole block, so it would stop early.
    let command = format!("dd bs=1 count={} status=none", sent.len());
    let (mut stream, handle) = open(&credentials, credentials.passkey()?, &command, relay.dial())?;
    stream.write_all(first)?;
    let mut echoed = read_until(&mut stream, |read| read.len() >= first.len())?;
    relay.silence();
    stream.write_all(second)?;
    // The second half was sealed and sent before the client noticed the dead
    // link, so only the client's backup can bring it to etserver.
    assert!(
        eventually(LIMIT, || relay.dropped_up()
            >= u64::try_from(second.len()).unwrap_or(u64::MAX)),
        "the second half never reached the dead link"
    );
    assert!(
        eventually(LIMIT, || handle.losses() >= 1),
        "the client never noticed the silent link"
    );
    echoed.extend(read_to_end(&mut stream)?);
    assert!(
        echoed == sent,
        "{} bytes echoed, not the {} sent",
        echoed.len(),
        sent.len()
    );
    assert!(relay.accepted() >= 2);
    assert_eq!(handle.exit_status(), Some(0));
    Ok(())
}

#[test]
#[ignore = "needs etserver 7.1.1: scripts/et-interop.sh runs it in CI"]
fn a_cut_connection_resumes_without_loss() -> TestResult {
    const LABEL: &str = "yebisu-et-cut";
    const COUNT: u32 = 120;
    let relay = Relay::start(etserver::etserver()?)?;
    let credentials = bootstrap()?;
    let (mut stream, handle) = open(
        &credentials,
        credentials.passkey()?,
        &counter(LABEL, COUNT, "0.05"),
        relay.dial(),
    )?;
    let mut output = read_until(&mut stream, |read| lines_of(read) >= 20)?;
    relay.cut();
    output.extend(read_to_end(&mut stream)?);
    exact_count(&output, LABEL, COUNT)?;
    assert!(handle.losses() >= 1, "the cut never reached the client");
    assert!(relay.accepted() >= 2);
    assert_eq!(handle.exit_status(), Some(0));
    Ok(())
}

/// The real passkey with its first character changed: still 32 letters or
/// digits, so only etserver's proof check can tell.
fn wrong_passkey(real: &str) -> String {
    let mut wrong = real.as_bytes().to_vec();
    if let Some(first) = wrong.first_mut() {
        *first = if *first == b'a' { b'b' } else { b'a' };
    }
    String::from_utf8(wrong).unwrap_or_default()
}

#[test]
#[ignore = "needs etserver 7.1.1: scripts/et-interop.sh runs it in CI"]
fn a_wrong_passkey_is_refused_and_the_session_goes_on() -> TestResult {
    let server = etserver::etserver()?;
    let credentials = bootstrap()?;
    // Positive control: the right passkey under the same id connects.
    let (mut stream, handle) = open(
        &credentials,
        credentials.passkey()?,
        "head -c 4",
        dial_to(server),
    )?;
    assert!(
        eventually(LIMIT, || handle.status() == Status::Connected),
        "the right passkey never connected: {:?}",
        handle.reason()
    );
    let wrong = Passkey::from_ascii(wrong_passkey(&credentials.passkey).as_bytes())?;
    let (mut refused, refused_handle) = open(&credentials, wrong, "echo taken", dial_to(server))?;
    assert!(
        eventually(LIMIT, || refused_handle.status() == Status::Ended),
        "the wrong passkey was not refused: {:?}",
        refused_handle.status()
    );
    assert_eq!(
        refused_handle.reason(),
        Some(Error::Refused(ConnectStatus::InvalidKey).to_string())
    );
    assert!(read_to_end(&mut refused)?.is_empty());
    // The session with the right passkey never lost its connection.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(handle.losses(), 0);
    assert_eq!(handle.status(), Status::Connected);
    stream.write_all(b"ping")?;
    assert_eq!(read_to_end(&mut stream)?, b"ping");
    assert_eq!(handle.exit_status(), Some(0));
    Ok(())
}
