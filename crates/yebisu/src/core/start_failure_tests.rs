//! What is said when a Herdr 2 link ends before herdr-core's hello. The core
//! client is the real one; the stream closes like an SSH channel whose
//! command ended.
use super::*;
use crate::shell::sidebar::model::{OfflineReason, offline_reason};
use herdr_ssh::JumpFailure;
use sheprd_core_client::Core;

const TARGET: &str = "alex@mac.example.com";

/// An exec channel that closed, and how its command ended. `broken` fails the
/// first write instead of ending the first read.
struct Closed {
    exit: Option<TunnelExit>,
    broken: bool,
}

impl Exits for Closed {
    fn wait_exit(&self, _: Duration) -> Option<TunnelExit> {
        self.exit.clone()
    }
}

impl Read for Closed {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for Closed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.broken {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The status text of a dial over a channel that ended with `exit`.
fn text(exit: Option<TunnelExit>, broken: bool, hops: &[&str]) -> String {
    let hops = hops.iter().map(|hop| (*hop).to_owned()).collect();
    match start(
        Closed { exit, broken },
        TARGET,
        || hops,
        |stream| Ok(Core::over(stream)?),
    ) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("a closed channel gave a core"),
    }
}

fn remote(exit_status: Option<u32>, stderr: &[u8]) -> Option<TunnelExit> {
    Some(TunnelExit::Remote {
        exit_status,
        stderr_tail: stderr.to_vec(),
    })
}

#[test]
fn issue_1975_a_core_killed_at_its_start_is_said_so() {
    for broken in [false, true] {
        let killed = text(remote(Some(137), b""), broken, &[]);
        assert!(killed.contains("herdr-core"), "{killed}");
        assert!(killed.contains("stopped when it started"), "{killed}");
        assert!(killed.contains("137"), "{killed}");
        // sshd names the signal and no status when no shell is in between.
        let signalled = text(remote(None, b""), broken, &[]);
        assert!(signalled.contains("stopped when it started"), "{signalled}");
        for text in [&killed, &signalled] {
            assert!(!text.contains("lost"), "{text}");
            assert!(!text.contains("found"), "{text}");
            assert!(!text.contains("I/O"), "{text}");
        }
        let missing = text(remote(Some(127), b""), broken, &[]);
        assert!(missing.contains("no herdr-core was found"), "{missing}");
    }
}

#[test]
fn issue_1975_a_core_that_ended_shows_its_own_words_as_plain_text() {
    let words = b"\x1b[31mhost key\x1b[0m\nCannot open \xe2\x80\xaestate\x07\n";
    let ended = text(remote(Some(1), words), false, &[]);
    assert!(
        ended.contains("(exit 1): host key Cannot open state"),
        "{ended}"
    );
    // The host's words never choose the label.
    for words in [&words[..], b"version mismatch", b"permission denied"] {
        let ended = text(remote(Some(1), words), false, &[]);
        assert_eq!(offline_reason(&ended), OfflineReason::HerdrNotRunning);
    }
    for status in [Some(127), Some(137), None] {
        let text = text(remote(status, b""), false, &[]);
        assert_eq!(
            offline_reason(&text),
            OfflineReason::HerdrNotRunning,
            "{text}"
        );
    }
}

#[test]
fn issue_1350_a_dial_names_the_hop_that_did_not_answer() {
    let hops = ["sh1@pro-dev.example.com", "sh1@pro-dev2.example.com"];
    let jump = Some(TunnelExit::Jump {
        leg: 1,
        failure: JumpFailure::Session(Failure::Timeout),
    });
    assert_eq!(
        text(jump, false, &hops),
        "sh1@pro-dev2.example.com did not answer in time from sh1@pro-dev.example.com."
    );
    let target = text(Some(TunnelExit::Ssh(Failure::Timeout)), false, &hops);
    assert!(
        target.ends_with("(through sh1@pro-dev2.example.com)"),
        "{target}"
    );
    assert_eq!(offline_reason(&target), OfflineReason::NoAnswer);
    // A key that changed between the scan and the dial is a key failure.
    let key = text(Some(TunnelExit::Ssh(Failure::HostKeyChanged)), false, &[]);
    assert_eq!(key, Error::UntrustedHost.to_string());
}

#[test]
fn an_end_without_a_reason_keeps_the_clients_error() {
    let lost = Error::from(sheprd_core_client::Error::Lost).to_string();
    assert_eq!(text(None, false, &[]), lost);
    let stopped = Some(TunnelExit::Ssh(Failure::Cancelled));
    assert_eq!(text(stopped, false, &[]), lost);
}

/// The desktop app said "not installed" for a core that was there but could
/// not be reached, and hid the core's own advice.
#[test]
fn issue_623_a_core_that_refuses_is_not_called_missing() {
    let missing = text(remote(Some(127), b""), false, &[]);
    assert!(missing.contains("install Herdr 2"), "{missing}");
    let hint = "stop it with hc server stop in an elevated terminal";
    let refused = text(
        remote(Some(1), format!("{hint}\r\n").as_bytes()),
        false,
        &[],
    );
    assert!(refused.ends_with(hint), "{refused}");
    for wrong in ["install", "found", "lost"] {
        assert!(!refused.contains(wrong), "{wrong}: {refused}");
    }
    for text in [missing, refused] {
        assert_eq!(offline_reason(&text), OfflineReason::HerdrNotRunning);
    }
}

#[test]
fn issue_126_the_hosts_reason_for_not_starting_is_shown() {
    let reason = "cannot start core: systemd-run: unrecognized option '--same-dir'";
    let shown = text(
        remote(Some(1), format!("{reason}\n\u{1b}[31m").as_bytes()),
        false,
        &[],
    );
    assert!(
        shown.contains("herdr-core on the host") && shown.ends_with(reason),
        "{shown}"
    );
    assert!(!shown.chars().any(char::is_control), "{shown:?}");
    let long = text(remote(Some(1), &[b'x'; 4096]), false, &[]);
    assert!(long.chars().count() <= 300, "{long}");
    let silent = text(remote(Some(1), b""), false, &[]);
    assert!(silent.ends_with("(exit 1)"), "{silent}");
}
