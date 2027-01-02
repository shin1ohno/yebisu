//! YT-12: the host-key check before a connect. A host saved with jumps or a
//! HostKeyAlias is scanned through its saved route and never directly; any
//! other host keeps the direct scan; a failure on the route names the jump
//! and is a key mismatch only when the key is. The recorder answers as the
//! SDK would and keeps every call.
use super::*;
use crate::{
    hosts::{
        mutants,
        pin_support::{check, hosts, options},
        routes::RouteError,
    },
    shell::sidebar::model::{OfflineReason, offline_reason},
};
use herdr_ssh::{Failure, JumpFailure, Target};
use sheprd_client::ssh::NewHostKey;
use std::cell::RefCell;

type Row = std::result::Result<(), String>;
type Direct = fn() -> std::result::Result<HostKeyScan, ScanStop>;
type Routed = fn() -> std::result::Result<RoutedFound, ScanStop>;

/// The owner's hosts (2026-12-15): `TARGET` saved with `-J JUMP`; the iPad
/// reaches `JUMP` and `DIRECT`, not `TARGET`.
const JUMP: &str = "sh1@work-pro.home.local";
const TARGET: &str = "sh1@claude.local:2222";
const DIRECT: &str = "sh1@pro-dev.home.local";
const ALIASED: &str = "alex@box.home.local";
const ALIAS: &str = "box-through-work";
/// Saved with `-o HostKeyAlias=ALIAS_ONLY_KEY` and no jump.
const ALIAS_ONLY: &str = "sam@lab.home.local";
const ALIAS_ONLY_KEY: &str = "lab-key";

fn ok<T>(result: Result<T>) -> std::result::Result<T, String> {
    result.map_err(|error| error.to_string())
}

fn saved() -> std::result::Result<SavedHosts, String> {
    Ok(hosts(
        &[JUMP, DIRECT, ALIASED, ALIAS_ONLY, TARGET],
        &[
            (TARGET, ok(options(&[JUMP], None))?),
            (ALIASED, ok(options(&[JUMP], Some(ALIAS)))?),
            (ALIAS_ONLY, ok(options(&[], Some(ALIAS_ONLY_KEY)))?),
        ],
    ))
}

#[derive(Debug, PartialEq)]
enum Call {
    Direct(String),
    Routed(RouteSpec),
}

/// A scanner that keeps each call and answers with `direct` or `routed`.
struct Recorder {
    calls: RefCell<Vec<Call>>,
    direct: Direct,
    routed: Routed,
    stage: Option<Stage>,
}

impl Scanner for Recorder {
    fn direct(&self, target: &str) -> std::result::Result<HostKeyScan, ScanStop> {
        self.calls
            .borrow_mut()
            .push(Call::Direct(target.to_owned()));
        (self.direct)()
    }

    fn routed(&self, spec: &RouteSpec) -> std::result::Result<RoutedFound, ScanStop> {
        self.calls.borrow_mut().push(Call::Routed(spec.clone()));
        (self.routed)()
    }

    fn stage(&self, _: &str) -> Option<Stage> {
        self.stage
    }
}

fn recorder(direct: Direct, routed: Routed) -> Recorder {
    Recorder {
        calls: RefCell::new(Vec::new()),
        direct,
        routed,
        stage: None,
    }
}

fn trusted() -> Recorder {
    recorder(
        || Ok(HostKeyScan::Trusted),
        || Ok(RoutedFound::Trusted { pinned: Vec::new() }),
    )
}

fn new_key() -> NewHostKey {
    NewHostKey::fixture_for_tests("known_hosts".into(), Vec::new())
}

fn parsed(target: &str) -> std::result::Result<Target, String> {
    Target::parse(target).map_err(|error| error.to_string())
}

/// The connect to `target` asked for ONE scan, through `target`'s saved
/// route: its saved jumps `through` and its saved pin name.
fn routed_once(saved: &SavedHosts, target: &str, through: &[&str], scanner: Recorder) -> Row {
    let calls = scanner.calls.into_inner();
    check(
        !calls.iter().any(|call| matches!(call, Call::Direct(_))),
        "the routed host was scanned directly",
    )?;
    let [Call::Routed(spec)] = calls.as_slice() else {
        return Err("the saved route was not scanned once".into());
    };
    check(
        spec.target() == &parsed(target)?,
        "the route does not end at the host",
    )?;
    check(
        spec.pin_name() == &ok(routes::pin_name(saved, target))?,
        "the route is not checked under the saved pin name",
    )?;
    let jumps = spec.jumps();
    check(
        jumps.len() == through.len(),
        "the route does not go through the saved jumps",
    )?;
    for (hop, jump) in jumps.iter().zip(through) {
        check(
            hop.target() == &parsed(jump)? && hop.pin_name() == &ok(routes::pin_name(saved, jump))?,
            "the route does not go through the saved jumps",
        )?;
    }
    Ok(())
}

/// 12a: the owner's host passes the check through its jump.
fn row_12a() -> Row {
    let saved = saved()?;
    let scanner = trusted();
    ok(gate(&saved, TARGET, &scanner))?;
    routed_once(&saved, TARGET, &[JUMP], scanner)
}

#[test]
fn yt_12a_a_host_with_jumps_is_checked_through_its_saved_route() -> Row {
    row_12a()
}

#[test]
fn yt_12a_nc_a_host_with_jumps_scanned_directly_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::ConnectScanDirect, row_12a),
        Err("the routed host was scanned directly".into())
    );
}

#[test]
fn yt_12a_an_alias_with_jumps_is_checked_under_the_alias() -> Row {
    let saved = saved()?;
    let scanner = trusted();
    ok(gate(&saved, ALIASED, &scanner))?;
    let alias = ok(routes::pin_name(&saved, ALIASED))?;
    check(
        alias.as_str() == ALIAS,
        "the saved pin name is not the alias",
    )?;
    routed_once(&saved, ALIASED, &[JUMP], scanner)
}

/// 12a: a host saved with an alias and no jump is checked under the alias,
/// where Add host pinned its key, and not under its own name.
fn row_12a_alias_only() -> Row {
    let saved = saved()?;
    let scanner = trusted();
    ok(gate(&saved, ALIAS_ONLY, &scanner))?;
    let alias = ok(routes::pin_name(&saved, ALIAS_ONLY))?;
    check(
        alias.as_str() == ALIAS_ONLY_KEY,
        "the saved pin name is not the alias",
    )?;
    routed_once(&saved, ALIAS_ONLY, &[], scanner)
}

#[test]
fn yt_12a_an_alias_without_jumps_is_checked_under_the_alias() -> Row {
    row_12a_alias_only()
}

#[test]
fn yt_12a_nc_an_alias_without_jumps_scanned_directly_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::ConnectScanDirect, row_12a_alias_only),
        Err("the routed host was scanned directly".into())
    );
}

#[test]
fn yt_12c_a_host_without_jumps_or_alias_keeps_the_direct_scan() -> Row {
    let saved = saved()?;
    for host in [DIRECT, JUMP, "sh1@unsaved.home.local"] {
        let scanner = trusted();
        ok(gate(&saved, host, &scanner))?;
        check(
            scanner.calls.into_inner() == vec![Call::Direct(host.to_owned())],
            "a host without jumps or alias was not scanned directly once",
        )?;
    }
    Ok(())
}

#[test]
fn yt_12c_a_direct_host_that_is_not_trusted_is_refused_as_before() -> Row {
    let saved = saved()?;
    let answers: [Direct; 2] = [
        || Ok(HostKeyScan::New(new_key())),
        || Ok(HostKeyScan::Refused(SshFailure::HostKey)),
    ];
    for answer in answers {
        let scanner = recorder(answer, || Err(ScanStop::RouteUnknown));
        check(
            matches!(gate(&saved, DIRECT, &scanner), Err(Error::UntrustedHost)),
            "a direct host's refusal is not an untrusted host",
        )?;
    }
    Ok(())
}

/// The error a direct check of `target` gives when its scan answers `direct`.
fn direct_error(target: &str, direct: Direct) -> std::result::Result<Error, String> {
    let scanner = recorder(direct, || Err(ScanStop::RouteUnknown));
    match gate(&saved()?, target, &scanner) {
        Err(error) => Ok(error),
        Ok(()) => Err("the check passed".into()),
    }
}

/// No direct host that was not reached is an untrusted one: the person is
/// told the real cause, whatever the scan's failure was.
#[test]
fn review_12381026352_a_host_not_reached_is_not_called_untrusted() -> Row {
    let rows: [(Direct, &str, OfflineReason); 4] = [
        (
            || Ok(HostKeyScan::Refused(SshFailure::Unreachable)),
            "the host is unreachable",
            OfflineReason::NoAnswer,
        ),
        (
            || Ok(HostKeyScan::Refused(SshFailure::NoRoute)),
            "there is no route to the host",
            OfflineReason::NoAnswer,
        ),
        (
            || Ok(HostKeyScan::Refused(SshFailure::LocalNetworkDenied)),
            "local network",
            OfflineReason::NotConnected,
        ),
        // A port that does not speak SSH is no sign-in problem.
        (
            || Ok(HostKeyScan::Refused(SshFailure::Other)),
            "the SSH connection failed",
            OfflineReason::NotConnected,
        ),
    ];
    for (answer, text, reason) in rows {
        let error = direct_error(DIRECT, answer)?;
        check(
            matches!(&error, Error::Ssh(shown) if shown.contains(text)),
            &format!("the failure is not told: {error}"),
        )?;
        let shown = offline_reason(&error.to_string());
        check(shown == reason, &format!("{error} is labelled {shown:?}"))?;
    }
    let error = direct_error(DIRECT, || Ok(HostKeyScan::Refused(SshFailure::HostKey)))?;
    check(
        matches!(error, Error::UntrustedHost),
        "a refused key is not an untrusted host",
    )
}

/// A key exchange that never ends is the scan's "unreachable" too: the text
/// says how far the connection came, and never speaks of a key.
#[test]
fn issue_1405_a_stalled_key_exchange_is_named_and_is_no_key_mismatch() -> Row {
    let mut scanner = recorder(UNREACHED, || Err(ScanStop::RouteUnknown));
    scanner.stage = Some(Stage::Negotiation);
    let Err(error) = gate(&saved()?, DIRECT, &scanner) else {
        return Err("the check passed".into());
    };
    let text = error.to_string();
    check(matches!(error, Error::Ssh(_)), &text)?;
    check(
        text.contains("did not answer in time") && text.contains("SSH negotiation"),
        &text,
    )?;
    check(offline_reason(&text) == OfflineReason::NoAnswer, &text)?;
    let changed = direct_error(DIRECT, || Ok(HostKeyScan::Refused(SshFailure::HostKey)))?;
    check(
        matches!(changed, Error::UntrustedHost),
        "a refused key is not an untrusted host",
    )
}

const UNREACHED: Direct = || Ok(HostKeyScan::Refused(SshFailure::Unreachable));

#[test]
fn issue_494_a_lan_host_not_reached_names_the_local_network_setting() -> Row {
    for host in [
        "me@192.168.121.106",
        "me@10.0.0.7:2222",
        "me@169.254.3.4",
        "me@[fe80::1]:22",
        "me@[fd12:3456::1]",
        "me@MacBook.LOCAL",
    ] {
        let text = direct_error(host, UNREACHED)?.to_string();
        check(
            text.contains("the host is unreachable")
                && text.contains("Local Network")
                && text.contains("iPadOS Settings"),
            &format!("{host}: {text}"),
        )?;
    }
    // Public and tailnet addresses do not ask for that permission.
    for host in [
        "me@203.0.113.9",
        "me@vps.example.com",
        "me@100.101.102.103",
        "me@[fd7a:115c:a1e0::5]",
        "me@local.example.com",
    ] {
        let text = direct_error(host, UNREACHED)?.to_string();
        check(
            text.contains("the host is unreachable") && !text.contains("Local Network"),
            &format!("{host}: {text}"),
        )?;
    }
    Ok(())
}

#[test]
fn review_11766053571_a_mac_not_reached_names_remote_login() -> Row {
    let error = direct_error("me@macbook.local", UNREACHED)?;
    let text = error.to_string();
    check(!matches!(error, Error::UntrustedHost), "called untrusted")?;
    check(
        text.contains("unreachable")
            && text.contains("Local Network")
            && text.contains("Remote Login"),
        &text,
    )?;
    check(
        offline_reason(&text) == OfflineReason::NoAnswer,
        "a Mac that did not answer has another label",
    )?;
    let public = direct_error("root@vps.example.com", UNREACHED)?.to_string();
    check(
        public.contains("unreachable") && public.contains("firewall") && !public.contains("Local"),
        &public,
    )
}

/// The error a check of `TARGET` gives when its routed scan answers with
/// `routed`, after one routed call and no direct one.
fn routed_error(routed: Routed) -> std::result::Result<Error, String> {
    let saved = saved()?;
    let scanner = recorder(|| Ok(HostKeyScan::Trusted), routed);
    let Err(error) = gate(&saved, TARGET, &scanner) else {
        return Err("the check passed".into());
    };
    check(
        matches!(scanner.calls.into_inner().as_slice(), [Call::Routed(_)]),
        "the failure did not come from one routed scan",
    )?;
    Ok(error)
}

#[test]
fn yt_12b_a_failure_at_the_jump_names_the_jump_and_is_no_key_mismatch() -> Row {
    let rows: [(Routed, &str); 2] = [
        (
            || {
                Err(ScanStop::Jump {
                    leg: 0,
                    failure: JumpFailure::NextUnreachable,
                })
            },
            "sh1@work-pro.home.local could not reach sh1@claude.local:2222 (claude.local:2222).",
        ),
        (
            || {
                Err(ScanStop::Jump {
                    leg: 0,
                    failure: JumpFailure::Session(Failure::Unreachable),
                })
            },
            // This iPad dials the first jump itself, so its hint is here.
            "sh1@work-pro.home.local is unreachable. Check its SSH port and firewall, and Local Network for yebisu in iPadOS Settings. If it is a Mac, turn on Remote Login in its System Settings > General > Sharing.",
        ),
    ];
    for (routed, text) in rows {
        let error = routed_error(routed)?;
        check(
            matches!(&error, Error::RouteFailed { text: shown } if shown == text),
            "a jump failure does not have its C1.6 text",
        )?;
        check(
            offline_reason(&error.to_string()) == OfflineReason::NoAnswer,
            "a jump that failed is shown as another reason",
        )?;
    }
    Ok(())
}

/// 12b: a destination the route did not reach names the last jump and is
/// not a key mismatch.
fn row_12b_unreached() -> Row {
    let error = routed_error(|| Ok(RoutedFound::Refused(SshFailure::Unreachable)))?;
    check(
        offline_reason(&error.to_string()) != OfflineReason::HostKeyMismatch,
        "an unreachable destination is labelled Host key mismatch",
    )?;
    check(
        error.to_string()
            == "SSH operation failed: the host is unreachable (through sh1@work-pro.home.local)",
        "the destination's failure does not name the last jump",
    )
}

#[test]
fn yt_12b_a_destination_the_route_did_not_reach_is_no_key_mismatch() -> Row {
    row_12b_unreached()
}

#[test]
fn yt_12b_nc_every_refusal_read_as_a_key_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::ConnectRefusalAsKey, row_12b_unreached),
        Err("an unreachable destination is labelled Host key mismatch".into())
    );
}

#[test]
fn yt_12b_an_alias_host_not_reached_is_no_key_mismatch() -> Row {
    let saved = saved()?;
    let scanner = recorder(
        || Ok(HostKeyScan::Trusted),
        || Ok(RoutedFound::Refused(SshFailure::Unreachable)),
    );
    let Err(error) = gate(&saved, ALIAS_ONLY, &scanner) else {
        return Err("the check passed".into());
    };
    check(
        error
            .to_string()
            .starts_with("SSH operation failed: the host is unreachable. "),
        "an alias host's failure is not its own text",
    )?;
    check(
        offline_reason(&error.to_string()) == OfflineReason::NoAnswer,
        "an unreachable alias host is shown as another reason",
    )
}

#[test]
fn yt_12b_a_key_outcome_through_the_route_is_a_key_mismatch() -> Row {
    let answers: [Routed; 3] = [
        || {
            Ok(RoutedFound::Changed {
                pinned: Vec::new(),
                offered: Vec::new(),
            })
        },
        || Ok(RoutedFound::New(new_key())),
        || Ok(RoutedFound::Refused(SshFailure::HostKey)),
    ];
    for answer in answers {
        let error = routed_error(answer)?;
        check(
            matches!(error, Error::UntrustedHost),
            "a key outcome is not an untrusted host",
        )?;
        check(
            offline_reason(&error.to_string()) == OfflineReason::HostKeyMismatch,
            "a key outcome is not labelled Host key mismatch",
        )?;
    }
    Ok(())
}

#[test]
fn yt_12d_a_saved_route_that_no_longer_holds_is_refused_before_any_scan() -> Row {
    let mut saved = saved()?;
    saved
        .ssh_options
        .insert(TARGET.to_owned(), ok(options(&["sh1@gone.invalid"], None))?);
    let scanner = trusted();
    check(
        matches!(
            gate(&saved, TARGET, &scanner),
            Err(Error::Route(RouteError::UnknownJump { .. }))
        ),
        "a broken route is not refused",
    )?;
    check(
        scanner.calls.into_inner().is_empty(),
        "a broken route was scanned",
    )
}
