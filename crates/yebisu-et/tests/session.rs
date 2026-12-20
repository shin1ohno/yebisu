//! One session against the fake etserver with simulated time: the start
//! order, disconnects, 60 s and 600 s stalls, unanswered KEEP_ALIVE, stderr
//! beside stdout, and catchup without loss or duplication, with every buffer
//! bounded.

#[path = "support/fake_server.rs"]
mod fake_server;

use std::time::Duration;

use fake_server::{Answer, Link};
use yebisu_et::Error;
use yebisu_et::backed::BACKUP_LIMIT;
use yebisu_et::proto::{ConnectStatus, PacketType};
use yebisu_et::session::{INPUT_LIMIT, OUTPUT_LIMIT, RETRY_LATER_LIMIT, STDERR_LIMIT, Status};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn line(source: &str, index: usize) -> Vec<u8> {
    format!("{source} {index}\n").into_bytes()
}

#[test]
fn a_session_starts_with_its_initial_payload() -> TestResult {
    let link = Link::started()?;
    assert_eq!(link.server.first_kind, Some(PacketType::InitialPayload));
    let payload = link.server.payload.as_ref().ok_or("no InitialPayload")?;
    assert_eq!(payload.command.as_deref(), Some("hc connect"));
    assert_eq!(payload.no_pty, Some(true));
    assert_eq!(payload.supports_exit_status, Some(true));
    assert_eq!(payload.disconnect_timeout_seconds, Some(3600));
    assert!(
        link.server.refusals.is_empty(),
        "{:?}",
        link.server.refusals
    );
    assert_eq!(link.session.sealed(), 1);
    assert_eq!(link.server.keep_alives, 0);
    Ok(())
}

/// The review of W0 (finding 2): before INITIAL_RESPONSE nothing but the
/// INITIAL_PAYLOAD is sealed, neither input nor KEEP_ALIVE.
#[test]
fn nothing_but_the_initial_payload_before_its_response() -> TestResult {
    let mut link = Link::new()?;
    assert_eq!(link.session.write_input(b"early"), 5);
    link.session.probe();
    link.dial()?;
    // ConnectRequest, challenge, ConnectAuth, final answer: the session seals
    // its INITIAL_PAYLOAD; etserver's answer to it is held back.
    for _ in 0..2 {
        let up = link.session.take_transmit();
        link.server.receive(&up);
        let down = link.server.take_transmit();
        link.session.receive(link.now, &down);
    }
    let held = link.session.take_transmit();
    link.now += Duration::from_secs(4);
    link.session.poll(link.now);
    assert_eq!(link.session.status(), Status::Unconfirmed);
    assert_eq!(link.session.sealed(), 1);
    assert!(link.session.take_transmit().is_empty());
    link.server.receive(&held);
    link.pump();
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.server.first_kind, Some(PacketType::InitialPayload));
    assert_eq!(link.server.input, b"early");
    assert!(
        link.server.refusals.is_empty(),
        "{:?}",
        link.server.refusals
    );
    Ok(())
}

/// T16: a first connection lost after its INITIAL_PAYLOAD ends the session;
/// the passkey never starts a second one.
#[test]
fn a_lost_first_connection_ends_the_session() -> TestResult {
    let mut link = Link::new()?;
    link.dial()?;
    for _ in 0..2 {
        let up = link.session.take_transmit();
        link.server.receive(&up);
        let down = link.server.take_transmit();
        link.session.receive(link.now, &down);
    }
    assert_eq!(link.session.sealed(), 1);
    link.session.fail(Error::Closed);
    assert_eq!(link.session.status(), Status::Ended);
    assert!(matches!(link.session.connect(link.now), Err(Error::Ended)));
    Ok(())
}

#[test]
fn stdout_and_stderr_stay_apart() -> TestResult {
    let mut link = Link::started()?;
    link.server.send_stdout(b"one ")?;
    link.server.send_stderr(b"warning: noise")?;
    link.server.send_stdout(b"two")?;
    link.pump();
    assert_eq!(link.output, b"one two");
    assert_eq!(link.session.stderr_tail(), b"warning: noise");
    Ok(())
}

#[test]
fn stderr_keeps_only_its_last_64_kib() -> TestResult {
    let mut link = Link::started()?;
    let mut sent = Vec::new();
    for index in 0..5_usize {
        let chunk = vec![b'a' + u8::try_from(index)?; 16 * 1024];
        link.server.send_stderr(&chunk)?;
        sent.extend_from_slice(&chunk);
    }
    link.pump();
    let tail = link.session.stderr_tail();
    assert_eq!(tail.len(), STDERR_LIMIT);
    assert_eq!(
        tail,
        sent.get(sent.len() - STDERR_LIMIT..).unwrap_or_default()
    );
    assert!(link.output.is_empty());
    Ok(())
}

/// Writes `count` numbered lines each way and records what was sent.
fn exchange(
    link: &mut Link,
    sent_out: &mut Vec<u8>,
    sent_in: &mut Vec<u8>,
    from: usize,
    count: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    for index in from..from + count {
        let out = line("out", index);
        link.server.send_stdout(&out)?;
        sent_out.extend_from_slice(&out);
        let input = line("in", index);
        if link.session.write_input(&input) != input.len() {
            return Err("input buffer full".into());
        }
        sent_in.extend_from_slice(&input);
    }
    Ok(())
}

#[test]
fn a_cut_connection_resumes_without_loss_or_duplication() -> TestResult {
    let mut link = Link::started()?;
    let (mut sent_out, mut sent_in) = (Vec::new(), Vec::new());
    exchange(&mut link, &mut sent_out, &mut sent_in, 0, 5)?;
    link.pump();
    // Both sides seal more; the link drops it in flight.
    exchange(&mut link, &mut sent_out, &mut sent_in, 5, 5)?;
    link.session.poll(link.now);
    link.cut();
    exchange(&mut link, &mut sent_out, &mut sent_in, 10, 5)?;
    link.run(Duration::from_secs(3), false)?;
    exchange(&mut link, &mut sent_out, &mut sent_in, 15, 5)?;
    link.pump();
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.session.losses(), 1);
    assert_eq!(link.output, sent_out);
    assert_eq!(link.server.input, sent_in);
    assert!(
        link.server.refusals.is_empty(),
        "{:?}",
        link.server.refusals
    );
    Ok(())
}

/// A catchup larger than one handshake clock's worth of the link still
/// completes, because bytes arriving are progress (review 7d32a9f0, item 1).
#[test]
fn a_slow_catchup_completes() -> TestResult {
    let mut link = Link::started()?;
    link.cut();
    let chunk = vec![b'c'; 64 * 1024];
    let mut sent = Vec::new();
    for _ in 0..64 {
        link.server.send_stdout(&chunk)?;
        sent.extend_from_slice(&chunk);
    }
    // 256 KiB per 500 ms step: the 4 MiB catchup takes about 8 s to arrive.
    link.down_rate = Some(256 * 1024);
    link.run(Duration::from_secs(20), false)?;
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.session.losses(), 1);
    assert_eq!(link.output.len(), sent.len());
    assert!(link.output == sent);
    Ok(())
}

/// The link goes silent for `stall`, as a half-open TCP connection or a
/// suspended network does, while both ends keep writing.
fn stall(stall: Duration) -> TestResult {
    let mut link = Link::started()?;
    let (mut sent_out, mut sent_in) = (Vec::new(), Vec::new());
    exchange(&mut link, &mut sent_out, &mut sent_in, 0, 3)?;
    link.pump();
    let end = link.now + stall;
    let mut index = 3;
    while link.now < end {
        link.step(true)?;
        if index < 40 {
            exchange(&mut link, &mut sent_out, &mut sent_in, index, 1)?;
            index += 1;
        }
    }
    assert_ne!(link.session.status(), Status::Connected);
    assert!(link.session.losses() >= 1);
    assert!(matches!(
        link.session.last_loss(),
        Some(Error::KeepAliveMissed | Error::HandshakeTimeout)
    ));
    link.run(Duration::from_secs(15), false)?;
    exchange(&mut link, &mut sent_out, &mut sent_in, index, 3)?;
    link.pump();
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.output, sent_out);
    assert_eq!(link.server.input, sent_in);
    assert!(
        link.server.refusals.is_empty(),
        "{:?}",
        link.server.refusals
    );
    Ok(())
}

#[test]
fn a_60_second_stall_loses_nothing() -> TestResult {
    stall(Duration::from_secs(60))
}

#[test]
fn a_600_second_stall_loses_nothing() -> TestResult {
    stall(Duration::from_secs(600))
}

/// A frozen client (the iPad in Background) sees no time pass at all; on
/// return its first look probes, and a dead socket is replaced.
#[test]
fn a_600_second_freeze_resumes_on_return() -> TestResult {
    let mut link = Link::started()?;
    let (mut sent_out, mut sent_in) = (Vec::new(), Vec::new());
    exchange(&mut link, &mut sent_out, &mut sent_in, 0, 2)?;
    link.pump();
    // etserver keeps writing while the client is frozen and its socket died.
    link.server.close();
    exchange(&mut link, &mut sent_out, &mut sent_in, 2, 2)?;
    link.now += Duration::from_secs(600);
    link.run(Duration::from_secs(15), false)?;
    link.pump();
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.output, sent_out);
    assert_eq!(link.server.input, sent_in);
    Ok(())
}

#[test]
fn an_unanswered_keep_alive_loses_the_connection() -> TestResult {
    let mut link = Link::started()?;
    link.server.echo = false;
    let start = link.now;
    while link.session.losses() == 0 {
        // This side's own writes do not keep the link alive.
        link.session.write_input(b"x");
        link.step(false)?;
        if link.now - start > Duration::from_secs(11) {
            return Err("no loss after two intervals".into());
        }
    }
    assert!(link.now - start >= Duration::from_secs(10));
    assert!(matches!(
        link.session.last_loss(),
        Some(Error::KeepAliveMissed)
    ));
    assert!(link.server.keep_alives >= 1);
    // With replies again, a reconnection confirms and then stays up.
    link.server.echo = true;
    link.run(Duration::from_secs(20), false)?;
    assert_eq!(link.session.status(), Status::Connected);
    let losses = link.session.losses();
    link.run(Duration::from_secs(60), false)?;
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.session.losses(), losses);
    Ok(())
}

#[test]
fn answered_keep_alives_keep_the_connection() -> TestResult {
    let mut link = Link::started()?;
    link.run(Duration::from_secs(60), false)?;
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.session.losses(), 0);
    assert!(link.server.keep_alives >= 10);
    Ok(())
}

#[test]
fn input_waits_in_a_bounded_buffer() -> TestResult {
    let mut link = Link::started()?;
    link.cut();
    let big = vec![b'i'; INPUT_LIMIT + 1000];
    assert_eq!(link.session.write_input(&big), INPUT_LIMIT);
    assert_eq!(link.session.write_input(b"more"), 0);
    link.run(Duration::from_secs(3), false)?;
    assert_eq!(link.server.input.len(), INPUT_LIMIT);
    assert_eq!(link.session.write_input(b"more"), 4);
    Ok(())
}

#[test]
fn the_backup_stays_bounded() -> TestResult {
    let mut link = Link::started()?;
    let chunk = vec![b'b'; 128 * 1024];
    let total = BACKUP_LIMIT + 2 * 1024 * 1024;
    let mut written = 0;
    while written < total {
        written += link.session.write_input(&chunk);
        link.pump();
        assert!(link.session.backup_bytes() <= BACKUP_LIMIT);
    }
    assert_eq!(link.server.input.len(), written);
    Ok(())
}

#[test]
fn output_waits_for_its_reader() -> TestResult {
    let mut link = Link::started()?;
    link.reading = false;
    let chunk = vec![b'o'; 16 * 1024];
    let mut sent = Vec::new();
    for _ in 0..(OUTPUT_LIMIT / chunk.len() + 64) {
        link.server.send_stdout(&chunk)?;
        sent.extend_from_slice(&chunk);
    }
    link.pump();
    assert!(!link.session.wants_bytes());
    // At most the packet that crossed the limit.
    assert!(link.session.output_len() <= OUTPUT_LIMIT + chunk.len());
    // A reader that stalls is not a dead link.
    link.run(Duration::from_secs(30), false)?;
    assert_eq!(link.session.losses(), 0);
    link.reading = true;
    link.pump();
    assert_eq!(link.output, sent);
    assert_eq!(link.session.status(), Status::Connected);
    Ok(())
}

#[test]
fn the_exit_status_ends_the_session_after_its_output() -> TestResult {
    let mut link = Link::started()?;
    link.server.send_stdout(b"bye")?;
    link.server.send_exit(3)?;
    link.pump();
    assert_eq!(link.output, b"bye");
    assert_eq!(link.session.exit_status(), Some(3));
    assert_eq!(link.session.status(), Status::Ended);
    assert!(link.session.end_reason().is_none());
    Ok(())
}

#[test]
fn a_kill_is_acknowledged() -> TestResult {
    let mut link = Link::started()?;
    link.session.kill();
    link.pump();
    assert!(link.server.killed);
    assert!(link.session.killed());
    assert_eq!(link.session.status(), Status::Ended);
    Ok(())
}

#[test]
fn retry_later_is_retried_a_bounded_number_of_times() -> TestResult {
    let mut link = Link::started()?;
    link.cut();
    link.server.answer = Answer::NoChallenge(Some(ConnectStatus::RetryLater.wire()));
    let ended = link.run(Duration::from_secs(120), false);
    assert!(matches!(ended, Err(Error::Ended)));
    assert!(matches!(
        link.session.end_reason(),
        Some(Error::RetryLimit(limit)) if *limit == RETRY_LATER_LIMIT
    ));
    Ok(())
}

#[test]
fn a_sequence_reset_ends_the_session() -> TestResult {
    let mut link = Link::started()?;
    link.cut();
    link.server.answer = Answer::SequenceReset;
    link.dial()?;
    link.pump();
    assert_eq!(link.session.status(), Status::Ended);
    assert!(matches!(
        link.session.end_reason(),
        Some(Error::UnexpectedReset)
    ));
    Ok(())
}
