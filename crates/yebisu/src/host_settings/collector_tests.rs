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
