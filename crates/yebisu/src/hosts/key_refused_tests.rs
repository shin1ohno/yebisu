use super::explain;
use crate::shell::sidebar::model::{OfflineReason, offline_reason};
use herdr_ssh::{Failure, JumpFailure};
use sheprd_client::ssh::SshFailure;

const TARGET: &str = "sh1@work-pro.home.local";

#[test]
fn review_1512010987_a_refused_key_says_what_to_do_on_an_ipad() {
    // As Herdr 1 and the scans say it, and as Herdr 2's own dial does.
    for words in [SshFailure::Auth.to_string(), Failure::Auth.to_string()] {
        let text = explain(&words, TARGET);
        assert!(
            text.starts_with("sh1@work-pro.home.local refused this iPad's key"),
            "{text}"
        );
        assert!(text.contains("~/.ssh/authorized_keys"), "{text}");
        for desktop in ["agent", "ControlMaster", "terminal", "device"] {
            assert!(!text.contains(desktop), "{text}");
        }
        assert_eq!(offline_reason(&text), OfflineReason::SignInFailed);
    }
}

#[test]
fn a_jump_that_refuses_the_key_is_not_reported_as_the_target() {
    let failure = JumpFailure::Session(Failure::Auth);
    let words = herdr_ssh::Error::Jump { leg: 0, failure }.to_string();
    assert!(words.contains(&Failure::Auth.to_string()), "{words}");
    assert_eq!(explain(&words, TARGET), words);
}

#[test]
fn other_failures_keep_their_words() {
    for words in [
        SshFailure::Unreachable.to_string(),
        SshFailure::HostKey.to_string(),
        "authentication".into(),
    ] {
        assert_eq!(explain(&words, TARGET), words);
    }
}
