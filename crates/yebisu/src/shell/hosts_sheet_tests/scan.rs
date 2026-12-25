use super::*;
use crate::Error;
use crate::setup::Reply;
use crate::shell::add_host::{AddHostStep, Notice};

#[test]
fn scan_in_flight_blocks_second_scan_and_trust() {
    let mut state = scanning_state();
    let Some(session) = state.add.as_mut() else {
        panic!("sheet is open");
    };
    assert!(session.flow.scanning);
    assert!(!session.flow.can_scan(), "second Scan while one runs");
    assert!(session.begin_scan().is_none());
    // Even with a fingerprint on screen, Trust waits for the running job.
    session.flow.step = AddHostStep::Trust;
    session.flow.scanned_fingerprint = Some(FINGERPRINT.into());
    assert!(!session.flow.can_trust(), "Trust while a job runs");
    assert!(!session.flow.begin_trust());
    // A trust in flight blocks a second Trust and a Scan.
    session.flow.scanning = false;
    assert!(session.flow.begin_trust());
    assert!(!session.flow.can_trust() && !session.flow.can_scan());
    assert!(!session.flow.begin_trust());
}

#[test]
fn cancel_stops_the_scan_and_keeps_the_host() {
    let mut state = scanning_state();
    let Some(session) = state.add.as_mut() else {
        panic!("sheet is open");
    };
    session.cancel_scan();
    assert!(!session.flow.scanning);
    assert_eq!(session.flow.typed_host, HOST);
    assert_eq!(session.notice, Some(Notice::Cancelled));
    assert!(session.flow.can_scan(), "a new Scan may start");
    // The cancelled scan answers late: nothing is running, so it is stale.
    session.finish_scan(
        HOST,
        ScanOutcome::New {
            fingerprint: FINGERPRINT.into(),
        },
    );
    assert_eq!(session.flow.step, AddHostStep::Address);
    assert!(session.flow.scanned_fingerprint.is_none());
}

#[test]
fn failed_scan_keeps_typed_host() {
    let mut state = scanning_state();
    state.observe(&Err(Error::Ssh("the host is unreachable".into())));
    let Some(session) = state.add.as_ref() else {
        panic!("sheet is open");
    };
    assert_eq!(session.flow.typed_host, HOST, "the typed host stays");
    assert!(!session.flow.scanning);
    assert_eq!(session.flow.step, AddHostStep::Address);
    let lines = session
        .notice
        .as_ref()
        .map(Notice::lines)
        .unwrap_or_default();
    assert!(lines.iter().any(|l| l.contains("the host is unreachable")));
    assert!(session.notice.as_ref().is_some_and(Notice::offers_retry));
    assert!(session.flow.can_scan(), "Retry scans the same host");
}

#[test]
fn mismatch_shows_both_fingerprints() {
    let mut state = scanning_state();
    state.observe(&Ok(Reply::Mismatch {
        target: HOST.into(),
        options: Default::default(),
        expected: "ED25519 SHA256:EXPECTED".into(),
        seen: "ED25519 SHA256:SEEN".into(),
    }));
    let Some(session) = state.add.as_ref() else {
        panic!("sheet is open");
    };
    let lines = session
        .notice
        .as_ref()
        .map(Notice::lines)
        .unwrap_or_default();
    assert!(lines.iter().any(|l| l.contains("ED25519 SHA256:EXPECTED")));
    assert!(lines.iter().any(|l| l.contains("ED25519 SHA256:SEEN")));
    assert!(lines.iter().any(|l| l.contains("Refused")));
    assert!(!session.flow.can_trust(), "a changed key is never trusted");
    assert!(session.flow.scanned_fingerprint.is_none());
    assert!(!session.notice.as_ref().is_some_and(Notice::offers_retry));
    assert_eq!(session.flow.typed_host, HOST);
}

#[test]
fn issue_100_a_changed_key_names_the_way_out_and_stays_refused() {
    let mut state = scanning_state();
    state.observe(&Ok(Reply::Mismatch {
        target: HOST.into(),
        options: Default::default(),
        expected: "SHA256:EXPECTED".into(),
        seen: "SHA256:SEEN".into(),
    }));
    let session = state.add.as_mut().unwrap_or_else(|| panic!("sheet"));
    let text = session
        .notice
        .as_ref()
        .map(Notice::lines)
        .unwrap_or_default()
        .join("\n");
    for step in [
        "delete it in Hosts",
        "add it again",
        "compare the new fingerprint",
    ] {
        assert!(text.contains(step), "no {step:?} in {text}");
    }
    // No promise for a key that changes on every connection.
    assert!(text.contains("new key each time"), "{text}");
    assert_eq!(session.flow.step, AddHostStep::Address);
    assert!(!session.flow.can_trust() && !session.flow.begin_trust());
    assert!(!session.can_sign_in(), "signed in past a changed key");
    assert!(!session.notice.as_ref().is_some_and(Notice::offers_retry));
}

/// Add host says the same as a connect: what was not reached and what to check.
#[test]
fn review_11766053571_add_host_names_the_likely_causes_of_no_answer() {
    use sheprd_client::ssh::{HostKeyScan, SshFailure};
    for (host, local) in [("me@macbook.local", true), ("root@vps.example.com", false)] {
        let mut state = HostsSheetState::default();
        state.open_add(SheetMode::Add, host);
        let started = state.add.as_mut().and_then(|s| s.begin_scan());
        assert_eq!(started.as_deref(), Some(host));
        state.observe(&Ok(Reply::Scanned(
            host.into(),
            Default::default(),
            HostKeyScan::Refused(SshFailure::Unreachable),
            String::new(),
        )));
        let lines = state
            .add
            .as_ref()
            .and_then(|s| s.notice.as_ref())
            .map(Notice::lines)
            .unwrap_or_default()
            .join(" ");
        assert!(lines.contains("the host is unreachable"), "{lines}");
        assert!(lines.contains("firewall"), "{lines}");
        assert_eq!(lines.contains("Local Network"), local, "{host}: {lines}");
        assert_eq!(lines.contains("Remote Login"), local, "{host}: {lines}");
    }
}

/// Adding a computer by its LAN address: when it does not answer, the notice
/// names the address and the setting to check, and asks for no other network
/// product. A public address gets no word about the local network.
#[test]
fn review_14909392320_a_lan_address_not_reached_names_the_real_precondition() {
    use sheprd_client::ssh::{HostKeyScan, SshFailure};
    for (host, address, local) in [
        ("user@192.168.1.20", "192.168.1.20", true),
        ("user@203.0.113.5", "203.0.113.5", false),
    ] {
        let mut state = HostsSheetState::default();
        state.open_add(SheetMode::Add, host);
        let started = state.add.as_mut().and_then(|s| s.begin_scan());
        assert_eq!(started.as_deref(), Some(host));
        // What a scan of a host without jumps answers on iPadOS, also when
        // Local Network is refused.
        state.observe(&Ok(Reply::Scanned(
            host.into(),
            Default::default(),
            HostKeyScan::Refused(SshFailure::Unreachable),
            String::new(),
        )));
        let Some(session) = state.add.as_ref() else {
            panic!("the sheet stays open");
        };
        let Some(notice) = session.notice.as_ref() else {
            panic!("a notice says why");
        };
        let lines = notice.lines().join(" ");
        assert_eq!(lines.contains("Local Network"), local, "{lines}");
        assert_eq!(lines.contains("iPadOS Settings"), local, "{lines}");
        assert!(lines.contains("SSH port"), "{lines}");
        for blame in ["Tailscale", "not running"] {
            assert!(!lines.contains(blame), "{lines}");
        }
        assert!(notice.offers_retry());
        assert!(
            session.flow.typed_host.contains(address),
            "the address stays"
        );
    }
}
