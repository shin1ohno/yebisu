use super::*;
use crate::host_settings::{
    authority::Owner,
    test_support::{
        FakeChannel, FakeConnector, Gate, HOST, PATH, TOML, leaked_owner, ready_owner, selection,
        service, wait, wait_for,
    },
};
use std::{sync::atomic::Ordering, time::Duration};

fn finished(status: &Status) -> bool {
    matches!(status.state, State::Finished(_)) || status.unavailable.is_some()
}

fn file_of(status: &Status) -> Option<&FileState> {
    match &status.state {
        State::Finished(snapshot) => Some(&snapshot.file),
        _ => None,
    }
}

#[test]
fn a_connected_host_without_a_retained_authority_never_execs() {
    // Herdr 1 bridge, mock and replaced-key connections all look like this.
    let owner = leaked_owner();
    owner
        .select(selection(HOST, Some(PATH), true))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let connector = FakeConnector::with(vec![FakeChannel::exits(Some(0), TOML)]);
    let service = service(owner, &connector);
    service.begin(5, Instant::now());
    assert_eq!(
        service.status(Instant::now()).unavailable,
        Some(Error::CredentialUnavailable)
    );
    assert_eq!(connector.opens(), 0);
}

#[test]
fn an_unapproved_reader_or_an_unknown_path_never_execs() {
    for (path, approved, expected) in [
        (Some(PATH), false, Error::UnsupportedReader),
        (None, true, Error::UnknownPath),
    ] {
        let owner = ready_owner();
        owner
            .select(selection(HOST, path, approved))
            .unwrap_or_else(|e| panic!("{e:?}"));
        let connector = FakeConnector::with(vec![FakeChannel::exits(Some(0), TOML)]);
        let service = service(owner, &connector);
        service.begin(5, Instant::now());
        assert_eq!(service.status(Instant::now()).unavailable, Some(expected));
        assert_eq!(connector.opens(), 0);
    }
}

#[test]
fn one_accepted_read_runs_one_fixed_command_and_publishes_the_parsed_file() {
    let owner = ready_owner();
    let connector = FakeConnector::with(vec![FakeChannel::exits(Some(0), TOML)]);
    let service = service(owner, &connector);
    service.begin(5, Instant::now());
    let status = wait(&service, finished);
    assert!(matches!(file_of(&status), Some(FileState::Parsed(_))));
    assert_eq!(connector.opens(), 1);
    let commands = connector
        .commands
        .lock()
        .map(|commands| commands.clone())
        .unwrap_or_default();
    assert_eq!(commands.len(), 1);
    assert!(commands[0].starts_with("exec /usr/bin/python3 -I -S -B -c '"));
    assert!(commands[0].ends_with('\''));
    assert!(!service.quarantined());
}

#[test]
fn a_changed_generation_credential_trust_host_path_or_view_never_execs() {
    // Each change lands after the read was accepted and before it dispatches:
    // the first read's end is held open while the second waits in the slot.
    type Change = fn(&Owner);
    let changes: [(&str, Change); 6] = [
        ("credential", |owner| owner.bump_credential()),
        ("trust", |owner| owner.bump_trust()),
        ("retire", |owner| owner.retire(HOST, 5)),
        ("host", |owner| {
            let _ = owner.select(selection("other@127.0.0.1:2222", Some(PATH), true));
        }),
        ("path", |owner| {
            let _ = owner.select(selection(HOST, Some("/home/tester/other.toml"), true));
        }),
        ("view", |owner| owner.deselect()),
    ];
    for (name, change) in changes {
        let owner = ready_owner();
        let gate = Arc::new(Gate::default());
        let mut first = FakeChannel::stalled();
        first.end_gate = Some(gate.clone());
        let reading = first.reading.clone();
        let connector = FakeConnector::with(vec![first, FakeChannel::exits(Some(0), TOML)]);
        let service = service(owner, &connector);
        service.begin(5, Instant::now());
        wait_for(|| reading.load(Ordering::Acquire));
        service.begin(5, Instant::now());
        change(owner);
        gate.release();
        wait(&service, |status| !status.loading());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(connector.opens(), 1, "{name}: the second read dispatched");
        assert!(
            !matches!(
                file_of(&service.status(Instant::now())),
                Some(FileState::Parsed(_))
            ),
            "{name}: a stale read published"
        );
    }
}

#[test]
fn a_result_whose_owner_changed_after_the_exit_is_discarded() {
    let owner = ready_owner();
    let connector = FakeConnector::with(vec![FakeChannel::exits(Some(0), TOML)]);
    let service = service(owner, &connector);
    service.before_publish(Arc::new(move || owner.bump_trust()));
    service.begin(5, Instant::now());
    let status = wait(&service, |status| !status.loading());
    assert!(!matches!(file_of(&status), Some(FileState::Parsed(_))));
    assert_eq!(connector.opens(), 1);
}

#[test]
fn a_late_reply_of_an_older_request_never_replaces_the_newer_read() {
    let owner = ready_owner();
    let gate = Arc::new(Gate::default());
    let mut first = FakeChannel::exits(Some(0), TOML);
    first.end_gate = Some(gate.clone());
    let ended = first.ended.clone();
    let connector = FakeConnector::with(vec![first, FakeChannel::stalled()]);
    let service = service(owner, &connector);
    service.begin(5, Instant::now());
    wait_for(|| ended.load(Ordering::Acquire) == 1);
    service.begin(5, Instant::now());
    let newer = wait(&service, |status| status.loading());
    gate.release();
    wait_for(|| connector.opens() == 2);
    let after = service.status(Instant::now());
    assert_eq!(identity_of(&after), identity_of(&newer));
    assert!(after.loading());
    service.cancel();
}

#[test]
fn an_unproven_teardown_quarantines_every_later_read_for_the_process() {
    let owner = ready_owner();
    let mut first = FakeChannel::stalled();
    first.end_complete = false;
    let reading = first.reading.clone();
    let connector = FakeConnector::with(vec![first, FakeChannel::exits(Some(0), TOML)]);
    let service = service(owner, &connector);
    service.begin(5, Instant::now());
    wait_for(|| reading.load(Ordering::Acquire));
    service.cancel();
    wait_for(|| service.quarantined());
    // Closing and reopening the page does not reset it.
    owner.deselect();
    owner
        .select(selection(HOST, Some(PATH), true))
        .unwrap_or_else(|e| panic!("{e:?}"));
    service.begin(5, Instant::now());
    assert_eq!(
        service.status(Instant::now()).unavailable,
        Some(Error::UnsupportedTeardownFence)
    );
    assert_eq!(connector.opens(), 1);
}

#[test]
fn a_provably_ended_read_releases_the_slot_for_the_next_one() {
    let owner = ready_owner();
    let connector = FakeConnector::with(vec![
        FakeChannel::exits(Some(0), TOML),
        FakeChannel::exits(Some(40), b""),
    ]);
    let service = service(owner, &connector);
    service.begin(5, Instant::now());
    wait(&service, finished);
    service.begin(5, Instant::now());
    let status = wait(&service, |status| {
        matches!(file_of(status), Some(FileState::Missing))
    });
    assert_eq!(file_of(&status), Some(&FileState::Missing));
    assert_eq!(connector.opens(), 2);
    assert!(!service.quarantined());
}

#[test]
fn the_queue_counts_against_the_total_deadline() {
    let owner = ready_owner();
    let connector = FakeConnector::with(vec![FakeChannel::exits(Some(0), TOML)]);
    let service = service(owner, &connector);
    let accepted = Instant::now()
        .checked_sub(Duration::from_secs(21))
        .unwrap_or_else(Instant::now);
    service.begin(5, accepted);
    let status = wait(&service, |status| !status.loading());
    assert_eq!(file_of(&status), Some(&FileState::Failed(Error::Timeout)));
    assert_eq!(connector.opens(), 0);
}

#[test]
fn stderr_text_and_file_bytes_never_reach_the_status() {
    let owner = ready_owner();
    let mut channel = FakeChannel::exits(Some(46), b"");
    channel.exit = Some(herdr_ssh::TunnelExit::Remote {
        exit_status: Some(46),
        stderr_tail: vec![b'S'; 5000],
    });
    let connector = FakeConnector::with(vec![channel]);
    let service = service(owner, &connector);
    service.begin(5, Instant::now());
    let status = wait(&service, finished);
    assert_eq!(
        file_of(&status),
        Some(&FileState::Failed(Error::UnknownReaderFailure))
    );
    assert!(!format!("{status:?}").contains("SSSS"));
}

#[test]
fn a_read_queued_before_an_unproven_teardown_is_dropped_not_sent() {
    // Order: A is reading, B is requested (cancelling A), A's end proves nothing.
    let owner = ready_owner();
    let gate = Arc::new(Gate::default());
    let mut first = FakeChannel::stalled();
    first.end_complete = false;
    first.end_gate = Some(gate.clone());
    let reading = first.reading.clone();
    let ending = first.ended.clone();
    let connector = FakeConnector::with(vec![first, FakeChannel::exits(Some(0), TOML)]);
    let service = service(owner, &connector);
    service.begin(5, Instant::now());
    wait_for(|| reading.load(Ordering::Acquire));
    service.begin(5, Instant::now());
    wait_for(|| ending.load(Ordering::Acquire) == 1);
    gate.release();
    wait_for(|| service.quarantined());
    let status = wait(&service, |status| !status.loading());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        connector.opens(),
        1,
        "a queued exec dispatched after Unproven"
    );
    assert_eq!(status.unavailable, Some(Error::UnsupportedTeardownFence));
    assert!(!matches!(file_of(&status), Some(FileState::Parsed(_))));
}

/// Waits at most `budget` for the first read's channel to be ended.
fn ended_within(ended: &std::sync::atomic::AtomicUsize, budget: Duration) -> bool {
    let until = Instant::now() + budget;
    while Instant::now() < until {
        if ended.load(Ordering::Acquire) == 1 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    ended.load(Ordering::Acquire) == 1
}

#[test]
fn a_trust_or_key_revocation_stops_the_read_in_flight() {
    // Not only the publication: the running channel is asked to end. 250 ms is
    // the observation window; the plan's 100 ms budget is a target, not a bound.
    type Change = fn(&Owner);
    let changes: [(&str, Change); 4] = [
        ("trust", |owner| owner.bump_trust()),
        ("credential", |owner| owner.bump_credential()),
        ("retire", |owner| owner.retire(HOST, 5)),
        ("view", |owner| owner.deselect()),
    ];
    for (name, change) in changes {
        let owner = ready_owner();
        let first = FakeChannel::stalled();
        let reading = first.reading.clone();
        let ended = first.ended.clone();
        let connector = FakeConnector::with(vec![first]);
        let service = service(owner, &connector);
        service.begin(5, Instant::now());
        wait_for(|| reading.load(Ordering::Acquire));
        change(owner);
        assert!(
            ended_within(&ended, Duration::from_millis(250)),
            "{name}: the revoked read kept running"
        );
        let status = wait(&service, |status| !status.loading());
        assert!(!matches!(file_of(&status), Some(FileState::Parsed(_))));
        assert_eq!(connector.opens(), 1);
    }
}

/// The page has nothing to look at on an interval: a result raises the wake
/// of whoever asked last, and a read without one has a deadline.
#[test]
fn a_result_raises_and_a_stalled_read_has_a_deadline() {
    let owner = ready_owner();
    let connector = FakeConnector::with(vec![
        FakeChannel::exits(Some(0), TOML),
        FakeChannel::stalled(),
    ]);
    let service = service(owner, &connector);
    let earlier = crate::wake::tests::installed();
    assert_eq!(service.deadline(), None);
    service.begin(5, Instant::now());
    crate::wake::tests::wait_raised(&earlier);
    assert!(finished(&service.status(Instant::now())));
    assert_eq!(service.deadline(), None, "nothing is awaited any more");
    // The same worker thread, asked from a window opened later.
    let later = crate::wake::tests::installed();
    let asked = Instant::now();
    service.begin(5, asked);
    assert_eq!(service.deadline(), Some(asked + TIMEOUT));
    // Expiry stops a read that runs, so let the worker start it first.
    wait_for(|| connector.opens() == 2);
    assert!(service.status(asked).loading());
    assert!(!service.status(asked + TIMEOUT).loading());
    assert_eq!(service.deadline(), None);
    crate::wake::tests::wait_raised(&later);
    assert!(!earlier.lower());
}
