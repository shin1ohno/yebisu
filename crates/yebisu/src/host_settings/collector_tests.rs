use super::*;
use crate::host_settings::test_support::{Event, FakeChannel};
use std::sync::atomic::Ordering;

fn run(channel: &mut FakeChannel, within: Duration) -> Result<Option<Vec<u8>>, Error> {
    collect(channel, Instant::now() + within, &AtomicBool::new(false))
}

#[test]
fn a_small_file_is_returned_and_stdin_is_closed_first() {
    let mut channel = FakeChannel::exits(Some(0), b"abc");
    assert_eq!(
        run(&mut channel, Duration::from_secs(5)),
        Ok(Some(b"abc".to_vec()))
    );
    assert!(channel.input_closed.load(Ordering::Acquire));
}

#[test]
fn missing_and_empty_are_different_results() {
    assert_eq!(
        run(
            &mut FakeChannel::exits(Some(40), b""),
            Duration::from_secs(5)
        ),
        Ok(None)
    );
    assert_eq!(
        run(
            &mut FakeChannel::exits(Some(0), b""),
            Duration::from_secs(5)
        ),
        Ok(Some(Vec::new()))
    );
}

#[test]
fn exactly_the_cap_is_accepted_and_one_more_byte_is_rejected_before_append() {
    let at_cap = vec![b'a'; MAX_BYTES];
    let mut channel = FakeChannel::exits(Some(0), &at_cap);
    assert_eq!(
        run(&mut channel, Duration::from_secs(5)),
        Ok(Some(at_cap.clone()))
    );
    // Once the buffer is full the next read asks for one byte, never more.
    let smallest = channel
        .wants
        .lock()
        .map(|wants| wants.iter().copied().min().unwrap_or(0))
        .unwrap_or(0);
    assert_eq!(smallest, 1);
    let over = vec![b'a'; MAX_BYTES + 1];
    let mut channel = FakeChannel::exits(Some(0), &over);
    assert_eq!(
        run(&mut channel, Duration::from_secs(5)),
        Err(Error::TooLarge)
    );
}

#[test]
fn a_nonzero_exit_discards_the_bytes() {
    let mut channel = FakeChannel::exits(Some(42), b"partial");
    assert_eq!(
        run(&mut channel, Duration::from_secs(5)),
        Err(Error::PermissionDenied)
    );
}

#[test]
fn eof_alone_is_not_success() {
    let mut channel = FakeChannel::exits(Some(0), b"abc");
    channel.exit = None;
    assert_eq!(
        run(&mut channel, Duration::from_millis(150)),
        Err(Error::Timeout)
    );
}

#[test]
fn a_trickle_cannot_extend_the_total_deadline() {
    let mut channel = FakeChannel::exits(Some(0), b"");
    channel.events = (0..10_000)
        .flat_map(|_| [Event::Data(vec![b'x']), Event::Idle])
        .collect();
    channel.exit = None;
    let started = Instant::now();
    assert_eq!(
        run(&mut channel, Duration::from_millis(200)),
        Err(Error::Timeout)
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn cancel_stops_the_read_and_is_seen_before_a_late_exit() {
    let cancel = AtomicBool::new(true);
    let mut channel = FakeChannel::exits(Some(0), b"abc");
    assert_eq!(
        collect(
            &mut channel,
            Instant::now() + Duration::from_secs(5),
            &cancel
        ),
        Err(Error::Cancelled)
    );
    // A cancel before anything started sends nothing and reads nothing.
    assert!(!channel.input_closed.load(Ordering::Acquire));
}

#[test]
fn a_read_error_is_a_transport_failure() {
    let mut channel = FakeChannel::exits(Some(0), b"");
    channel.events = [Event::Fail].into();
    assert_eq!(
        run(&mut channel, Duration::from_secs(5)),
        Err(Error::Transport)
    );
}

#[test]
fn a_missing_exit_with_a_body_is_a_protocol_error_not_missing() {
    // security-plan-2 section 4: an invalid status/body combination is never Missing.
    let mut channel = FakeChannel::exits(Some(40), b"unexpected body");
    assert_eq!(
        run(&mut channel, Duration::from_secs(5)),
        Err(Error::Protocol)
    );
    let mut channel = FakeChannel::exits(Some(40), b"x");
    assert_eq!(
        run(&mut channel, Duration::from_secs(5)),
        Err(Error::Protocol)
    );
}

/// The reviewed contract, written out: 64 KiB of raw body and not one byte more.
/// Fixtures here never derive from `MAX_BYTES`, so changing it fails this test.
const CONTRACT_BYTES: usize = 65_536;

#[test]
fn the_cap_is_the_reviewed_64_kib_contract_not_whatever_max_bytes_says() {
    assert_eq!(MAX_BYTES, CONTRACT_BYTES);
    let at_cap = vec![b'a'; CONTRACT_BYTES];
    assert_eq!(
        run(
            &mut FakeChannel::exits(Some(0), &at_cap),
            Duration::from_secs(5)
        ),
        Ok(Some(at_cap.clone()))
    );
    let over = vec![b'a'; CONTRACT_BYTES + 1];
    assert_eq!(
        run(
            &mut FakeChannel::exits(Some(0), &over),
            Duration::from_secs(5)
        ),
        Err(Error::TooLarge)
    );
    assert!(matches!(
        crate::host_settings::parse(Some(&over)),
        crate::host_settings::FileState::Failed(Error::TooLarge)
    ));
    // The reader on the host keeps the same contract independently.
    let reader = crate::host_settings::command::READER;
    for text in [
        "while len(body) <= 65536:",
        "min(4096, 65537 - len(body))",
        "if len(body) > 65536:",
    ] {
        assert!(reader.contains(text), "the reader lost {text:?}");
    }
}

/// herdr-app#445: the command ended, but a child it left in the background
/// holds its output open, so no more bytes and no end ever come.
#[test]
fn issue_445_a_child_that_holds_the_output_cannot_outlast_the_limit() {
    let mut channel = FakeChannel::exits(Some(0), b"");
    channel.events = [Event::Data(b"child".to_vec()), Event::Idle].into();
    channel.idle_forever = true;
    let started = Instant::now();
    assert_eq!(
        run(&mut channel, Duration::from_millis(200)),
        Err(Error::Timeout)
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}
