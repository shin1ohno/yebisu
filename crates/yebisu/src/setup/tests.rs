use super::*;
use crate::Error;
use sheprd_client::ssh::SshFailure;

#[test]
fn save_failure_is_visible_and_clears_pending_trust() {
    let mut setup = Setup {
        busy: true,
        ..Setup::default()
    };
    setup.apply(Err(Error::Storage(std::io::Error::other(
        "disk-full-negative-control",
    ))));
    assert!(!setup.busy);
    assert!(setup.status.contains("disk-full-negative-control"));
    assert!(setup.status.contains("could not save or read"));
    assert!(setup.pending.is_none());
}

#[test]
fn changed_host_is_refused_without_showing_a_fingerprint() {
    let mut setup = Setup::default();
    setup.apply(Ok(Reply::Scanned(
        "a@mac".into(),
        SshOptions::default(),
        HostKeyScan::Refused(SshFailure::HostKey),
        String::new(),
    )));
    assert!(setup.status.contains("Host refused"));
    assert!(setup.pending.is_none());
    assert!(setup.fingerprints.is_empty());
}

#[test]
fn invalid_key_is_not_displayed() {
    let mut setup = Setup::default();
    setup.apply(Err(Error::InvalidKeyLine));
    assert!(setup.status.contains("unexpected key comment"));
}

fn saved_hosts(selected: &str) -> SavedHosts {
    SavedHosts {
        targets: vec!["existing@host".into(), selected.into()],
        selected: selected.into(),
        ..Default::default()
    }
}

#[test]
fn trust_reply_adds_host_to_setup_list_without_reload() {
    let mut setup = Setup::default();
    setup.apply(Ok(Reply::Saved(saved_hosts("trusted@host"), "pin".into())));
    assert_eq!(setup.hosts, ["existing@host", "trusted@host"]);
    assert_eq!(setup.target, "trusted@host");
    assert_eq!(setup.fingerprints, "pin");
    assert!(setup.status.contains("Host key trusted"));
    assert!(setup.pending.is_none());
}

#[test]
fn authentication_reply_adds_host_to_setup_list_without_reload() {
    let mut setup = Setup::default();
    setup.apply(Ok(Reply::Authenticated(
        saved_hosts("authenticated@host"),
        "SSH authenticated".into(),
    )));
    assert_eq!(setup.hosts, ["existing@host", "authenticated@host"]);
    assert_eq!(setup.target, "authenticated@host");
    assert_eq!(setup.status, "SSH authenticated");
    setup.apply(Err(Error::Storage(std::io::Error::other("save failed"))));
    assert_eq!(setup.hosts, ["existing@host", "authenticated@host"]);
}

#[test]
fn any_reply_of_the_startup_load_ends_the_waiting() {
    let mut setup = Setup {
        busy: true,
        loading: true,
        ..Setup::default()
    };
    setup.apply(Err(Error::InvalidKeyLine));
    assert!(
        setup.loaded && !setup.loading,
        "a failed load still ends the waiting"
    );
    // Later replies are not loads.
    let mut later = Setup::default();
    later.apply(Ok(Reply::Saved(saved_hosts("a@host"), "pin".into())));
    assert!(!later.loaded);
    let mut loaded = Setup {
        busy: true,
        loading: true,
        ..Setup::default()
    };
    loaded.apply(Ok(Reply::Hosts(saved_hosts("a@host"), String::new())));
    assert!(loaded.loaded && !loaded.loading);
    assert_eq!(loaded.hosts, ["existing@host", "a@host"]);
}

#[test]
fn mismatch_reply_clears_the_pending_key_and_trusts_nothing() {
    let mut setup = Setup {
        fingerprints: "stale".into(),
        ..Setup::default()
    };
    setup.apply(Ok(Reply::Mismatch {
        target: "a@host".into(),
        options: SshOptions::default(),
        expected: "ED25519 SHA256:A".into(),
        seen: "ED25519 SHA256:B".into(),
    }));
    assert!(setup.pending.is_none());
    assert!(setup.fingerprints.is_empty());
    assert!(setup.status.contains("Refused"));
}

/// YT-7: the Load's hosts go through `set_hosts`, which keeps the saved
/// options for the sheet; a job's options are the typed ones, or the saved
/// ones for `Pending::Saved`.
#[test]
fn loaded_hosts_keep_their_options_and_a_job_reads_its_pending_options() {
    let options = SshOptions {
        jumps: vec!["existing@host".into()],
        host_key_alias: None,
    };
    let mut hosts = saved_hosts("a@host");
    hosts.ssh_options.insert("a@host".into(), options.clone());
    let mut setup = Setup::default();
    setup.apply(Ok(Reply::Hosts(hosts.clone(), String::new())));
    assert_eq!(setup.saved_options("a@host"), Some(&options));
    assert_eq!(setup.saved_options("existing@host"), None);
    assert_eq!(Pending::Saved.options(&hosts, "a@host"), options);
    assert_eq!(
        Pending::Typed(SshOptions::default()).options(&hosts, "a@host"),
        SshOptions::default()
    );
    assert_eq!(
        Pending::Saved.options(&hosts, "existing@host"),
        SshOptions::default()
    );
}

/// A Windows host answers the `/bin/sh` check with its shell's own exit: the
/// message must not call Herdr missing, nor the sign-in failed.
#[test]
fn issue_440_a_check_the_host_cannot_run_is_not_a_missing_herdr() {
    use std::os::unix::process::ExitStatusExt as _;
    let refused = sheprd_client::Error::RemoteCommand(std::process::ExitStatus::from_raw(1 << 8));
    let text = check_refused(&refused)
        .unwrap_or_else(|| panic!("the exit reads as any SSH error"))
        .to_string();
    assert!(text.contains("could not run the Herdr check"), "{text}");
    assert!(text.contains("Signed in"), "{text}");
    assert!(!text.contains("missing") && !text.contains("not installed"));
    assert!(check_refused(&sheprd_client::Error::RemoteOutput).is_none());
}

/// A network on which no port answers.
struct Silent;

impl stage::Network for Silent {
    fn lookup(&self, _: &str, port: u16) -> std::io::Result<Vec<std::net::SocketAddr>> {
        Ok(vec![([192, 0, 2, 1], port).into()])
    }

    fn connect(&self, _: std::net::SocketAddr) -> std::io::Result<()> {
        Err(std::io::ErrorKind::TimedOut.into())
    }
}

/// The sign-in connects again after its scan: a host that went away in
/// between did not refuse this iPad.
#[test]
fn review_12381026352_a_sign_in_that_lost_the_host_is_no_refusal() {
    let text = |failure| probe_refusal(failure, &[], "me@macbook.local", &Silent).to_string();
    let gone = text(SshFailure::Unreachable);
    assert!(gone.contains("the host is unreachable"), "{gone}");
    assert!(gone.contains("Local Network"), "{gone}");
    assert!(!gone.contains("refused"), "{gone}");
    let refused = text(SshFailure::Auth);
    assert!(refused.contains("refused this iPad's key"), "{refused}");
    assert_eq!(text(SshFailure::HostKey), Error::UntrustedHost.to_string());
}
