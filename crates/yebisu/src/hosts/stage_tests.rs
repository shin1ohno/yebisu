//! Issue 1092: what Add host, a connect and the diagnostics log say about a
//! host that was not reached.
use super::*;
use crate::{
    hosts::ssh_options::SshOptions,
    setup::{Reply, probe_refusal, staged},
    shell::{
        add_host::{Notice, SheetMode},
        hosts_sheet::HostsSheetState,
        sidebar::model::{OfflineReason, offline_reason},
    },
};
use sheprd_client::ssh::{HostKeyScan, SshFailure};
use std::collections::BTreeSet;

const HOST: &str = "alex@box.example:22222";

/// A network with one answer for each step.
struct Fake {
    found: bool,
    connect: Option<io::ErrorKind>,
}

impl Network for Fake {
    fn lookup(&self, _: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        if self.found {
            Ok(vec![
                ([192, 0, 2, 1], port).into(),
                ([192, 0, 2, 2], port).into(),
            ])
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn connect(&self, _: SocketAddr) -> io::Result<()> {
        self.connect.map_or(Ok(()), |kind| Err(kind.into()))
    }
}

fn fake(found: bool, connect: Option<io::ErrorKind>) -> Fake {
    Fake { found, connect }
}

/// What Add host shows after a scan that answered "unreachable".
fn add_host(network: &Fake) -> String {
    let mut state = HostsSheetState::default();
    state.open_add(SheetMode::Add, HOST);
    state.add.as_mut().and_then(|s| s.begin_scan());
    let reply = Reply::Scanned(
        HOST.into(),
        SshOptions::default(),
        HostKeyScan::Refused(SshFailure::Unreachable),
        String::new(),
    );
    state.observe(&staged(reply, network));
    let notice = state.add.and_then(|session| session.notice);
    assert!(notice.as_ref().is_some_and(Notice::offers_retry));
    notice.map(|n| n.lines().join(" ")).unwrap_or_default()
}

#[test]
fn issue_1092_a_failed_connection_names_its_stage() {
    let rows = [
        (fake(false, None), "name was not found"),
        (
            fake(true, Some(io::ErrorKind::ConnectionRefused)),
            "nothing accepts connections on port 22222",
        ),
        (
            fake(true, Some(io::ErrorKind::TimedOut)),
            "port 22222 did not answer",
        ),
        (fake(true, None), "SSH negotiation did not finish"),
    ];
    let mut texts = BTreeSet::new();
    let mut codes = BTreeSet::new();
    for (network, words) in rows {
        let connect = probe_refusal(SshFailure::Unreachable, &[], HOST, &network).to_string();
        let shown = add_host(&network);
        // The notice says which step of Add host failed, then why.
        let why = shown.strip_prefix("Could not check the host key: ");
        for text in [
            why.unwrap_or_default().to_owned(),
            format!("Herdr 2: {connect}"),
        ] {
            assert!(text.contains(words), "{words}: {text}");
            for wrong in ["key", "sign", "authentication", "Unreachable"] {
                assert!(!text.contains(wrong), "{wrong}: {text}");
            }
            assert_eq!(offline_reason(&text), OfflineReason::NoAnswer, "{text}");
            texts.insert(text);
        }
        let code = find(HOST, &network).map(Stage::code).unwrap_or_default();
        assert_eq!(crate::diagnostics::allowed(code), Some(code), "not logged");
        assert!(!code.contains("box") && !code.contains("alex"));
        codes.insert(code);
    }
    let refused = probe_refusal(SshFailure::Auth, &[], HOST, &fake(true, None)).to_string();
    assert!(refused.contains("key"), "{refused}");
    assert_eq!(offline_reason(&refused), OfflineReason::SignInFailed);
    texts.insert(refused);
    assert_eq!((texts.len(), codes.len()), (9, 4), "{texts:?}");
}

#[test]
fn issue_1092_a_host_behind_a_jump_is_not_dialed_to_find_the_stage() {
    struct Never;
    impl Network for Never {
        fn lookup(&self, _: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
            panic!("this iPad may not reach that host itself")
        }
        fn connect(&self, _: SocketAddr) -> io::Result<()> {
            panic!("this iPad may not reach that host itself")
        }
    }
    let hops = ["me@jump.example".to_owned()];
    let text = probe_refusal(SshFailure::Unreachable, &hops, HOST, &Never).to_string();
    assert!(text.ends_with("(through me@jump.example)"), "{text}");
    let options = SshOptions {
        jumps: hops.to_vec(),
        host_key_alias: None,
    };
    let refused = HostKeyScan::Refused(SshFailure::Unreachable);
    let reply = Reply::Scanned(HOST.into(), options, refused, String::new());
    assert!(staged(reply, &Never).is_ok());
}

#[test]
fn the_systems_own_steps_tell_a_closed_port_from_an_open_one() -> io::Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let target = format!("me@{}", listener.local_addr()?);
    assert_eq!(find(&target, &System), Some(Stage::Negotiation));
    drop(listener);
    assert_eq!(find(&target, &System), Some(Stage::Refused));
    assert_eq!(find("not a target", &System), None);
    Ok(())
}
