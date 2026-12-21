//! E2a and E2b: a Herdr 2 dial over the fake ET client. The default (no ET
//! destination) dials SSH and touches nothing of ET; NC `EtByDefault`. A
//! tailnet destination dials ET with the plan's bootstrap, address, command
//! and timeout; a failed start, a refused bootstrap (an unpinned host) and
//! a LAN answer dial SSH. A core that lets its ET stream go ends the
//! session; NC `EtKeepsOnDrop`. Destination limit: a host saved with the
//! default dials ET only at a tailnet address (NC `EtLimitByDefault`,
//! `EtAnyAddress`), and a host set to no limit dials ET at a LAN address
//! (NC `EtLimitIgnored`). Optional destination: a host set to no limit
//! without a destination of its own dials ET at what the host part of its
//! target resolves to, resolved once (NC `EtNoHostAddress`), never at
//! loopback or 0.0.0.0 (NC `EtDialsLoopback`, `EtDialsThisNetwork`), and a
//! destination of its own wins (NC `EtHostAddressFirst`).
use super::{
    destination::{Destination, ET_PORT, HostEt, Limit},
    registry::{self, Revisions},
    seam::{Bootstrap, DISCONNECT_TIMEOUT, Duplex, Start},
    test_support::{BOOTSTRAP_COMMAND, FakeClient, FakeLink, FakeRevisions},
    transport::{Dialed, Env, Host, core_over, dial},
};
use crate::hosts::mutants::{self, Mutant};
use std::{
    cell::{Cell, RefCell},
    io::{self, Cursor},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

const COMMAND: &str = "hc connect --session default";
const SSH: &str = "ssh stream";

fn generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 41);
    NEXT.fetch_add(1, Ordering::AcqRel)
}

fn tailnet_answer(_: &Destination) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![
        SocketAddr::from((Ipv4Addr::new(192, 168, 1, 4), 2022)),
        SocketAddr::from((Ipv4Addr::new(100, 70, 1, 4), 2022)),
    ])
}

fn lan_answer(_: &Destination) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::from((
        Ipv4Addr::new(192, 168, 1, 4),
        2022,
    ))])
}

/// `destination` under `limit`.
fn setting(destination: &str, limit: Limit) -> HostEt {
    let parsed =
        Destination::parse(destination).unwrap_or_else(|error| panic!("{destination}: {error:?}"));
    HostEt::at(parsed, limit)
}

/// `target` saved with `destination` under the default limit, as the
/// settings file reads a host saved without one. Its epoch is taken first,
/// as the device's dial takes it before it reads the setting.
fn host<'a>(target: &'a str, destination: Option<&str>) -> Host<'a> {
    Host {
        target,
        epoch: registry::epoch(target),
        et: destination.map(|text| setting(text, Limit::default())),
        jumps: false,
        history_qa: false,
    }
}

/// `target` saved with `destination` under `limit`.
fn limited<'a>(target: &'a str, destination: &str, limit: Limit) -> Host<'a> {
    Host {
        et: Some(setting(destination, limit)),
        ..host(target, None)
    }
}

/// `target` set to no limit without a destination of its own.
fn own_address(target: &str) -> Host<'_> {
    let et = HostEt::new(None, Limit::Any)
        .unwrap_or_else(|error| panic!("no limit without a destination: {error:?}"));
    Host {
        et: Some(et),
        ..host(target, None)
    }
}

/// The bootstrap channels opened, and a bootstrap that opens one, or
/// refuses as an unpinned host's dial does.
#[derive(Clone, Default)]
struct Bootstraps(Arc<Mutex<Vec<String>>>);

impl Bootstraps {
    fn opened(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn bootstrap(&self, pinned: bool) -> Bootstrap {
        let opened = self.0.clone();
        Box::new(move |command: &str| {
            if !pinned {
                return Err(crate::Error::UntrustedHost);
            }
            opened
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(command.to_owned());
            Ok(Box::new(Cursor::new(Vec::new())) as Box<dyn Duplex>)
        })
    }
}

struct Run<'a> {
    client: &'a FakeClient,
    resolve: &'a dyn Fn(&Destination) -> io::Result<Vec<SocketAddr>>,
    revisions: Option<Revisions>,
    pinned: bool,
}

/// One dial of `host` as the link `generation`; what it produced and how
/// often SSH was dialed.
fn run(
    host: &Host<'_>,
    generation: u64,
    bootstraps: &Bootstraps,
    run: Run<'_>,
    ssh: crate::Result<&'static str>,
) -> (crate::Result<Dialed<&'static str>>, u32) {
    let ssh_dials = Cell::new(0);
    let fake_revisions = FakeRevisions::new(run.revisions.unwrap_or((0, 0)));
    let client: &dyn Start = run.client;
    let env = Env {
        client: Some(client),
        resolve: run.resolve,
        revisions: run.revisions,
        current: fake_revisions.reader(),
    };
    let bootstrap = bootstraps.bootstrap(run.pinned);
    let dialed = registry::dialing(generation, || {
        dial(host, COMMAND, env, bootstrap, || {
            ssh_dials.set(ssh_dials.get() + 1);
            ssh
        })
    });
    (dialed, ssh_dials.get())
}

fn ok_run<'a>(client: &'a FakeClient) -> Run<'a> {
    Run {
        client,
        resolve: &tailnet_answer,
        revisions: Some((1, 2)),
        pinned: true,
    }
}

/// The default host: whether it dialed SSH without resolving, starting or
/// registering anything.
fn default_dials_ssh_only() -> bool {
    let client = FakeClient::new(FakeLink::new(true), false);
    let bootstraps = Bootstraps::default();
    let resolved = Cell::new(0);
    let resolve = |destination: &Destination| {
        resolved.set(resolved.get() + 1);
        tailnet_answer(destination)
    };
    let generation = generation();
    let target = "dev@100.70.1.4";
    let (dialed, ssh_dials) = run(
        &host(target, None),
        generation,
        &bootstraps,
        Run {
            resolve: &resolve,
            ..ok_run(&client)
        },
        Ok(SSH),
    );
    matches!(dialed, Ok(Dialed::Ssh(SSH)))
        && ssh_dials == 1
        && resolved.get() == 0
        && client.starts() == 0
        && bootstraps.opened().is_empty()
        && registry::carried(generation).is_none()
}

#[test]
fn e2b_a_host_without_an_et_setting_dials_ssh_as_before() {
    assert!(default_dials_ssh_only());
}

#[test]
fn e2b_nc_et_by_default_fails_the_default_row() {
    assert!(!mutants::with(Mutant::EtByDefault, default_dials_ssh_only));
}

#[test]
fn e2a_a_tailnet_destination_dials_et_through_the_pinned_bootstrap() {
    let link = FakeLink::new(true);
    let client = FakeClient::new(link.clone(), false);
    let bootstraps = Bootstraps::default();
    let generation = generation();
    let target = "e2a-et@invalid.test";
    let (dialed, ssh_dials) = run(
        &host(target, Some("pro-dev.tail.ts.net")),
        generation,
        &bootstraps,
        ok_run(&client),
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Et(_))), "not dialed over ET");
    assert_eq!(ssh_dials, 0);
    assert_eq!(bootstraps.opened(), vec![BOOTSTRAP_COMMAND.to_owned()]);
    let seen = client.seen.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].address,
        SocketAddrV4::new(Ipv4Addr::new(100, 70, 1, 4), ET_PORT)
    );
    assert_eq!(seen[0].command, COMMAND);
    assert_eq!(seen[0].disconnect_timeout, DISCONNECT_TIMEOUT);
    drop(seen);
    let Some(carried) = registry::carried(generation) else {
        panic!("the ET session was not registered under its link");
    };
    assert_eq!(carried.guard.host(), target);
    // The core lets its stream go: the session ends.
    drop(carried);
    drop(dialed);
    assert_eq!(link.kills(), 1);
    assert!(registry::carried(generation).is_none());
}

#[test]
fn e2a_a_core_that_does_not_start_over_et_falls_back_to_ssh_in_the_same_dial() {
    let link = FakeLink::new(true);
    let client = FakeClient::new(link.clone(), false);
    let (dialed, _) = run(
        &host("e2a-core@invalid.test", Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    let Ok(dialed) = dialed else {
        panic!("the dial failed");
    };
    let ssh_dials = Cell::new(0);
    let core = core_over(
        dialed,
        |_| Err::<&str, _>(crate::Error::Ssh("hc connect did not answer".into())),
        |stream| Ok(stream),
        || {
            ssh_dials.set(ssh_dials.get() + 1);
            Ok(SSH)
        },
    );
    assert_eq!(core.ok(), Some(SSH));
    assert_eq!(ssh_dials.get(), 1);
    assert_eq!(link.kills(), 1, "the ET session it gave up ends");
}

#[test]
fn e2a_a_core_that_starts_over_et_dials_nothing_else() {
    let client = FakeClient::new(FakeLink::new(true), false);
    let (dialed, _) = run(
        &host("e2a-core-ok@invalid.test", Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    let Ok(dialed) = dialed else {
        panic!("the dial failed");
    };
    let core = core_over(
        dialed,
        |_| Ok("et core"),
        |_| Ok("ssh core"),
        || -> crate::Result<&'static str> { panic!("SSH was dialed") },
    );
    assert_eq!(core.ok(), Some("et core"));
}

fn dropped_stream_kills() -> bool {
    let link = FakeLink::new(true);
    let client = FakeClient::new(link.clone(), false);
    let (dialed, _) = run(
        &host("e2a-drop@invalid.test", Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    drop(dialed);
    link.kills() == 1
}

#[test]
fn e2a_nc_keeping_the_session_on_drop_fails_the_row() {
    assert!(dropped_stream_kills());
    assert!(!mutants::with(Mutant::EtKeepsOnDrop, dropped_stream_kills));
}

#[test]
fn e2a_a_lan_destination_or_unknown_revisions_dial_ssh() {
    let client = FakeClient::new(FakeLink::new(true), false);
    let target = "e2a-lan@invalid.test";
    let (dialed, ssh_dials) = run(
        &host(target, Some("pro-dev.lan")),
        generation(),
        &Bootstraps::default(),
        Run {
            resolve: &lan_answer,
            ..ok_run(&client)
        },
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Ssh(SSH))));
    assert_eq!((ssh_dials, client.starts()), (1, 0));
    let (dialed, _) = run(
        &host(target, Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        Run {
            revisions: None,
            ..ok_run(&client)
        },
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Ssh(SSH))));
    assert_eq!(client.starts(), 0);
}

#[test]
fn e2a_a_failed_start_falls_back_to_ssh() {
    let client = FakeClient::new(FakeLink::new(true), true);
    let generation = generation();
    let (dialed, ssh_dials) = run(
        &host("e2a-fail@invalid.test", Some("pro-dev.tail.ts.net")),
        generation,
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Ssh(SSH))));
    assert_eq!((ssh_dials, client.starts()), (1, 1));
    assert!(registry::carried(generation).is_none());
}

#[test]
fn e2a_an_unpinned_host_is_refused_over_et_and_ssh_alike() {
    let client = FakeClient::new(FakeLink::new(true), false);
    let bootstraps = Bootstraps::default();
    let (dialed, ssh_dials) = run(
        &host("e2a-unpinned@invalid.test", Some("pro-dev.tail.ts.net")),
        generation(),
        &bootstraps,
        Run {
            pinned: false,
            ..ok_run(&client)
        },
        Err(crate::Error::UntrustedHost),
    );
    assert!(matches!(dialed, Err(crate::Error::UntrustedHost)));
    assert_eq!(ssh_dials, 1);
    assert!(bootstraps.opened().is_empty());
}

#[test]
fn e2a_after_a_lost_et_link_one_dial_is_ssh_then_et_again() {
    let link = FakeLink::new(true);
    let client = FakeClient::new(link.clone(), false);
    let target = "e2a-lost@invalid.test";
    let first = generation();
    let (dialed, _) = run(
        &host(target, Some("pro-dev.tail.ts.net")),
        first,
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    assert!(registry::abandon(first));
    drop(dialed);
    let (dialed, ssh_dials) = run(
        &host(target, Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    assert!(
        matches!(dialed, Ok(Dialed::Ssh(SSH))),
        "the fallback was ET"
    );
    assert_eq!(ssh_dials, 1);
    let (dialed, _) = run(
        &host(target, Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Et(_))));
}

#[test]
fn e2a_a_pinned_host_or_one_with_jumps_dials_ssh() {
    let client = FakeClient::new(FakeLink::new(true), false);
    let target = "e2a-pinned@invalid.test";
    let (dialed, _) = run(
        &host(target, Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Et(_))));
    let Some(watch) = client.watch() else {
        panic!("no watch handed to the client");
    };
    assert!(watch.cut() && watch.cut());
    assert!(!watch.cut(), "the third cut did not stop the client");
    let (dialed, _) = run(
        &host(target, Some("pro-dev.tail.ts.net")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    assert!(
        matches!(dialed, Ok(Dialed::Ssh(SSH))),
        "a pinned host dialed ET"
    );
    let mut jumping = host("e2a-jumps@invalid.test", Some("pro-dev.tail.ts.net"));
    jumping.jumps = true;
    let (dialed, _) = run(
        &jumping,
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Ssh(SSH))));
}

fn lan_run(client: &FakeClient) -> Run<'_> {
    Run {
        resolve: &lan_answer,
        ..ok_run(client)
    }
}

/// The address of the last ET start `client` saw.
fn last_address(client: &FakeClient) -> Option<SocketAddrV4> {
    client
        .seen
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .last()
        .map(|seen| seen.address)
}

/// The row: a host saved with the default limit dials SSH for a LAN answer,
/// and ET only at the tailnet address of a mixed one.
fn default_limit_keeps_et_inside_the_tailnet() -> bool {
    let client = FakeClient::new(FakeLink::new(true), false);
    let target = "limit-default@invalid.test";
    let (lan, lan_ssh_dials) = run(
        &host(target, Some("box.example")),
        generation(),
        &Bootstraps::default(),
        Run {
            resolve: &lan_answer,
            ..ok_run(&client)
        },
        Ok(SSH),
    );
    let lan_took_ssh =
        matches!(lan, Ok(Dialed::Ssh(SSH))) && lan_ssh_dials == 1 && client.starts() == 0;
    let (mixed, _) = run(
        &host(target, Some("box.example")),
        generation(),
        &Bootstraps::default(),
        ok_run(&client),
        Ok(SSH),
    );
    lan_took_ssh
        && matches!(mixed, Ok(Dialed::Et(_)))
        && last_address(&client) == Some(SocketAddrV4::new(Ipv4Addr::new(100, 70, 1, 4), ET_PORT))
}

#[test]
fn limit_a_host_saved_with_the_default_dials_et_only_inside_the_tailnet() {
    assert!(default_limit_keeps_et_inside_the_tailnet());
}

#[test]
fn limit_nc_no_limit_by_default_or_any_address_fails_the_default_row() {
    assert!(!mutants::with(
        Mutant::EtLimitByDefault,
        default_limit_keeps_et_inside_the_tailnet
    ));
    assert!(!mutants::with(
        Mutant::EtAnyAddress,
        default_limit_keeps_et_inside_the_tailnet
    ));
}

/// The row: a host set to no limit dials ET at the LAN address its
/// destination resolves to, through the pinned bootstrap, and no SSH.
fn no_limit_dials_et_at_a_lan_address() -> bool {
    let client = FakeClient::new(FakeLink::new(true), false);
    let bootstraps = Bootstraps::default();
    let (dialed, ssh_dials) = run(
        &limited("limit-any@invalid.test", "box.example", Limit::Any),
        generation(),
        &bootstraps,
        Run {
            resolve: &lan_answer,
            ..ok_run(&client)
        },
        Ok(SSH),
    );
    matches!(dialed, Ok(Dialed::Et(_)))
        && ssh_dials == 0
        && bootstraps.opened() == [BOOTSTRAP_COMMAND.to_owned()]
        && last_address(&client) == Some(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 4), ET_PORT))
}

#[test]
fn limit_a_host_set_to_no_limit_dials_et_at_any_address_it_resolves_to() {
    assert!(no_limit_dials_et_at_a_lan_address());
}

#[test]
fn limit_nc_ignoring_the_limit_fails_the_no_limit_row() {
    assert!(!mutants::with(
        Mutant::EtLimitIgnored,
        no_limit_dials_et_at_a_lan_address
    ));
}

#[test]
fn limit_a_host_set_to_no_limit_is_still_pinned_to_ssh_after_three_cuts() {
    let client = FakeClient::new(FakeLink::new(true), false);
    let target = "limit-any-pinned@invalid.test";
    let (dialed, _) = run(
        &limited(target, "box.example", Limit::Any),
        generation(),
        &Bootstraps::default(),
        lan_run(&client),
        Ok(SSH),
    );
    assert!(matches!(dialed, Ok(Dialed::Et(_))));
    let Some(watch) = client.watch() else {
        panic!("no watch handed to the client");
    };
    assert!(watch.cut() && watch.cut());
    assert!(!watch.cut(), "the third cut did not stop the client");
    drop(dialed);
    let (dialed, _) = run(
        &limited(target, "box.example", Limit::Any),
        generation(),
        &Bootstraps::default(),
        lan_run(&client),
        Ok(SSH),
    );
    assert!(
        matches!(dialed, Ok(Dialed::Ssh(SSH))),
        "a pinned host set to no limit dialed ET"
    );
}

/// The row: a host set to no limit without a destination of its own dials
/// ET at what the host part of its target resolves to, resolved once,
/// through the pinned bootstrap, and no SSH.
fn own_address_dials_et(target: &str) -> Result<(), String> {
    let client = FakeClient::new(FakeLink::new(true), false);
    let bootstraps = Bootstraps::default();
    let names = RefCell::new(Vec::new());
    let resolve = |name: &Destination| {
        names.borrow_mut().push(name.as_str().to_owned());
        lan_answer(name)
    };
    let (dialed, ssh_dials) = run(
        &own_address(target),
        generation(),
        &bootstraps,
        Run {
            resolve: &resolve,
            ..ok_run(&client)
        },
        Ok(SSH),
    );
    let names = names.take();
    if names != ["box.home.arpa"] {
        return Err(format!("resolved {names:?}"));
    }
    if !matches!(dialed, Ok(Dialed::Et(_))) || ssh_dials != 0 {
        return Err("not dialed over ET".into());
    }
    if bootstraps.opened() != [BOOTSTRAP_COMMAND.to_owned()] {
        return Err("the start skipped the pinned bootstrap".into());
    }
    let lan_address = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 4), ET_PORT);
    if last_address(&client) != Some(lan_address) {
        return Err("the plan's address is not the answer".into());
    }
    Ok(())
}

#[test]
fn optional_no_limit_without_a_destination_dials_et_at_the_host_address() {
    assert_eq!(own_address_dials_et("limit-own@box.home.arpa"), Ok(()));
}

#[test]
fn optional_nc_no_host_address_fails_the_dial_row() {
    assert_eq!(
        mutants::with(Mutant::EtNoHostAddress, || own_address_dials_et(
            "limit-own-nc@box.home.arpa"
        )),
        Err("resolved []".into())
    );
}

/// The row: the host's own address meets the classes ET never dials, as a
/// destination does: `target` answered with `answer` dials SSH and starts
/// no ET.
fn own_address_skips(target: &str, answer: Ipv4Addr) -> bool {
    let client = FakeClient::new(FakeLink::new(true), false);
    let resolve = move |_: &Destination| -> io::Result<Vec<SocketAddr>> {
        Ok(vec![SocketAddr::from((answer, 2022))])
    };
    let (dialed, ssh_dials) = run(
        &own_address(target),
        generation(),
        &Bootstraps::default(),
        Run {
            resolve: &resolve,
            ..ok_run(&client)
        },
        Ok(SSH),
    );
    matches!(dialed, Ok(Dialed::Ssh(SSH))) && ssh_dials == 1 && client.starts() == 0
}

#[test]
fn optional_the_host_address_is_never_dialed_at_loopback_or_this_network() {
    // A loopback literal in the Host field, and a name a sinkhole answers.
    assert!(own_address_skips(
        "limit-own-loopback@127.0.0.1",
        Ipv4Addr::LOCALHOST
    ));
    assert!(own_address_skips(
        "limit-own-sinkhole@blocked.example",
        Ipv4Addr::UNSPECIFIED
    ));
}

#[test]
fn optional_nc_dialing_loopback_or_this_network_fails_the_row() {
    assert!(!mutants::with(Mutant::EtDialsLoopback, || {
        own_address_skips("limit-own-loopback-nc@127.0.0.1", Ipv4Addr::LOCALHOST)
    }));
    assert!(!mutants::with(Mutant::EtDialsThisNetwork, || {
        own_address_skips(
            "limit-own-sinkhole-nc@blocked.example",
            Ipv4Addr::UNSPECIFIED,
        )
    }));
}

/// The row: a destination of its own wins over the host part of the
/// target, under either limit: the dial resolves the destination only.
fn the_destination_wins(target: &str) -> Result<(), String> {
    for limit in [Limit::Tailscale, Limit::Any] {
        let client = FakeClient::new(FakeLink::new(true), false);
        let names = RefCell::new(Vec::new());
        let resolve = |name: &Destination| {
            names.borrow_mut().push(name.as_str().to_owned());
            tailnet_answer(name)
        };
        let (dialed, _) = run(
            &limited(target, "box.tail.ts.net", limit),
            generation(),
            &Bootstraps::default(),
            Run {
                resolve: &resolve,
                ..ok_run(&client)
            },
            Ok(SSH),
        );
        let names = names.take();
        if names != ["box.tail.ts.net"] {
            return Err(format!("{limit:?} resolved {names:?}"));
        }
        if !matches!(dialed, Ok(Dialed::Et(_))) {
            return Err(format!("{limit:?} did not dial ET"));
        }
    }
    Ok(())
}

#[test]
fn optional_a_destination_of_its_own_wins_over_the_host_address() {
    assert_eq!(the_destination_wins("limit-named@box.lan"), Ok(()));
}

#[test]
fn optional_nc_host_address_first_fails_the_dial_row() {
    assert_eq!(
        mutants::with(Mutant::EtHostAddressFirst, || the_destination_wins(
            "limit-named-nc@box.lan"
        )),
        Err(r#"Tailscale resolved ["box.lan"]"#.into())
    );
}
