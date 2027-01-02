//! YT-9 (the Scan arm, B3) and the Load rows of YT-7, through `setup::scan`
//! and `setup::load_reply` on a fixture root (kept under `hosts/`, the files
//! M1 owns). The fake scanner answers as the SDK's routed scan does: from
//! the pins under the spec's pin name.
use crate::{
    Error, Result,
    hosts::{
        mutants::{self, Mutant},
        pin_support::{K1, K2, K3, Root, check, host_key, options, pin_name, save_pinned},
        routes::{self, published},
    },
    setup::{Pending, Reply, RoutedFound, ScanStop, Setup, load_reply, scan},
    shell::add_host::{AddHostFlow, AddHostStep, ScanOutcome},
};
use herdr_ssh::{HostKey, JumpFailure, Pins, Target};
use sheprd_client::ssh::{HostKeyFingerprint, HostKeyScan, NewHostKey, RouteSpec, SshFailure};
use std::{cell::RefCell, fs};

type Row = std::result::Result<(), String>;

fn ok<T>(result: Result<T>) -> std::result::Result<T, String> {
    result.map_err(|error| error.to_string())
}

const WORK_PRO: &str = "sh1@work-pro.home.local";
const ALIASED: &str = "sh1@100.126.36.47";
const DIRECT: &str = "sh1@10.0.0.7";
const ALIAS: &str = "work-pro.home.local";
const JUMP: &str = "sh1@pro-dev.home.local";
const BOX: &str = "alex@box.home.local";

fn fingerprint(key: &HostKey) -> HostKeyFingerprint {
    HostKeyFingerprint {
        kind: key.algorithm().to_owned(),
        bits: 256,
        fingerprint: key.fingerprint(),
    }
}

/// The SDK's routed scan over `root`: the host offers the keys `offered`
/// (one per key type) and ssh compares the pins under the spec's pin name.
/// Every spec is recorded.
fn scanner<'a>(
    root: &'a Root,
    offered: &'a [&'a str],
    calls: &'a RefCell<Vec<RouteSpec>>,
) -> impl FnOnce(&RouteSpec) -> std::result::Result<RoutedFound, ScanStop> + 'a {
    move |spec| {
        calls.borrow_mut().push(spec.clone());
        let offered = offered
            .iter()
            .map(|key| host_key(key))
            .collect::<Result<Vec<_>>>()
            .map_err(ScanStop::Other)?;
        let shown = |keys: &[HostKey]| keys.iter().map(fingerprint).collect();
        match root.pins(spec.pin_name()).map_err(ScanStop::Other)? {
            Pins::Keys(keys) if keys.iter().any(|key| offered.contains(key)) => {
                Ok(RoutedFound::Trusted {
                    pinned: shown(&keys),
                })
            }
            Pins::Keys(keys) if !keys.is_empty() => Ok(RoutedFound::Changed {
                pinned: shown(&keys),
                offered: shown(&offered),
            }),
            _ => Ok(RoutedFound::New(NewHostKey::fixture_for_tests(
                root.known_hosts_path(),
                shown(&offered),
            ))),
        }
    }
}

/// One table was published and it was empty.
fn only_empty(tables: Vec<Vec<(String, RouteSpec)>>) -> bool {
    tables.len() == 1 && tables[0].is_empty()
}

fn shown(root: &Root, name: &str) -> std::result::Result<String, String> {
    ok(root.store().fingerprints_named(&ok(pin_name(name))?))
}

/// 9a (D5, Add): a host whose alias names a pinned host scans Trusted with
/// the alias's keys, and the flow goes on to sign-in.
#[test]
fn yt_9a_an_alias_of_a_pinned_host_scans_trusted() -> Row {
    let root = ok(Root::new("yt9a"))?;
    ok(save_pinned(&root, &[(WORK_PRO, K1)]))?;
    let saved = ok(root.store().load_hosts())?;
    let calls = RefCell::new(Vec::new());
    let pending = Pending::Typed(ok(options(&[], Some(ALIAS)))?);
    let reply = ok(scan(
        &saved,
        ALIASED.into(),
        &pending,
        scanner(&root, &[K1], &calls),
    ))?;
    check(
        calls.borrow().first().map(|spec| spec.pin_name().as_str()) == Some(ALIAS),
        "the scanner did not get the alias as the pin name",
    )?;
    let Reply::Scanned(target, _, HostKeyScan::Trusted, fingerprints) = reply else {
        return Err("the scan did not answer Trusted".into());
    };
    check(
        fingerprints == shown(&root, ALIAS)?,
        "the alias's keys are not shown",
    )?;
    let mut flow = AddHostFlow {
        typed_host: target.clone(),
        ..AddHostFlow::default()
    };
    check(flow.begin_scan().is_some(), "the flow did not scan")?;
    flow.finish_scan(
        &target,
        &ScanOutcome::Pinned {
            fingerprint: fingerprints,
        },
    );
    check(
        flow.step == AddHostStep::SignIn,
        "the flow did not reach sign-in",
    )
}

/// 9b (Edit adds an alias): the shown fingerprints are the alias's, not the
/// ones saved under the host's own name.
fn row_9b(root: &Root) -> Row {
    ok(save_pinned(root, &[(DIRECT, K1), (WORK_PRO, K2)]))?;
    let saved = ok(root.store().load_hosts())?;
    let calls = RefCell::new(Vec::new());
    let pending = Pending::Typed(ok(options(&[], Some(ALIAS)))?);
    let reply = ok(scan(
        &saved,
        DIRECT.into(),
        &pending,
        scanner(root, &[K1, K2], &calls),
    ))?;
    let Reply::Scanned(_, _, _, fingerprints) = reply else {
        return Err("the scan did not answer".into());
    };
    check(
        fingerprints != shown(root, "10.0.0.7")?,
        "the scan showed the fingerprints saved under the own name",
    )?;
    check(
        fingerprints == shown(root, ALIAS)?,
        "the alias's keys are not shown",
    )
}

#[test]
fn yt_9b_an_edit_that_adds_an_alias_shows_the_alias_keys() -> Row {
    row_9b(&ok(Root::new("yt9b"))?)
}

#[test]
fn yt_9b_nc_a_spec_from_saved_options_shows_the_old_keys() {
    let root = Root::new("yt9b-nc").map_err(|error| error.to_string());
    let failed = root.and_then(|root| mutants::with(Mutant::ScanSavedOptions, || row_9b(&root)));
    assert_eq!(
        failed,
        Err("the scan showed the fingerprints saved under the own name".into())
    );
}

/// 9c: a changed key through a route is a Mismatch with both fingerprints;
/// the one scanner call carried the jump.
#[test]
fn yt_9c_a_changed_key_through_the_route_is_a_mismatch() -> Row {
    let root = ok(Root::new("yt9c"))?;
    ok(save_pinned(&root, &[(JUMP, K1), (BOX, K2)]))?;
    let saved = ok(root.store().load_hosts())?;
    let calls = RefCell::new(Vec::new());
    let pending = Pending::Typed(ok(options(&[JUMP], None))?);
    let reply = ok(scan(
        &saved,
        BOX.into(),
        &pending,
        scanner(&root, &[K3], &calls),
    ))?;
    let Reply::Mismatch { expected, seen, .. } = reply else {
        return Err("the scan did not answer Mismatch".into());
    };
    check(
        expected == shown(&root, "box.home.local")?,
        "expected is not the pin",
    )?;
    let offered = ok(host_key(K3))?;
    check(
        seen == format!("{} {}", offered.algorithm(), offered.fingerprint()),
        "seen is not the offered key",
    )?;
    let calls = calls.borrow();
    check(calls.len() == 1, "the scanner was not called once")?;
    let jumps = calls[0].jumps();
    check(
        jumps.len() == 1
            && Target::parse(JUMP).ok().as_ref() == Some(jumps[0].target())
            && jumps[0].pin_name().as_str() == "pro-dev.home.local",
        "the scan did not go through the jump",
    )
}

/// A jump's failure is the C1.6 text with the hop's saved target.
#[test]
fn a_jump_failure_is_the_route_text() -> Row {
    let root = ok(Root::new("yt9-jump"))?;
    ok(save_pinned(&root, &[(JUMP, K1)]))?;
    let saved = ok(root.store().load_hosts())?;
    let pending = Pending::Typed(ok(options(&[JUMP], None))?);
    let refused = scan(&saved, BOX.into(), &pending, |_| {
        Err(ScanStop::Jump {
            leg: 0,
            failure: JumpFailure::Prohibited,
        })
    });
    check(
        refused.err().map(|e| e.to_string())
            == Some(
                "sh1@pro-dev.home.local does not allow forwarding for this iPad. \
                 Install the line for sh1@pro-dev.home.local shown under SSH options."
                    .into(),
            ),
        "the jump failure is not the route text",
    )
}

/// The other stops and a refused destination, as the Scan arm shows them.
#[test]
fn every_other_stop_is_its_route_text() -> Row {
    let root = ok(Root::new("yt9-stops"))?;
    ok(save_pinned(&root, &[(JUMP, K1)]))?;
    let saved = ok(root.store().load_hosts())?;
    let pending = Pending::Typed(ok(options(&[JUMP], None))?);
    let shared = scan(&saved, BOX.into(), &pending, |_| {
        Err(ScanStop::RouteKeyShared { leg: 0 })
    });
    check(
        shared.err().map(|e| e.to_string())
            == Some(format!(
                "{JUMP} has the same host key as {BOX}. This route is refused."
            )),
        "the shared key is not the route text",
    )?;
    let unknown = scan(&saved, BOX.into(), &pending, |_| {
        Err(ScanStop::RouteUnknown)
    });
    check(
        unknown.err().map(|e| e.to_string())
            == Some("This host's route is not loaded. Close and reopen Hosts.".into()),
        "an unknown route is not the route text",
    )?;
    let refused = scan(&saved, BOX.into(), &pending, |_| {
        Ok(RoutedFound::Refused(SshFailure::Unreachable))
    });
    check(
        matches!(
            refused,
            Ok(Reply::Scanned(
                _,
                _,
                HostKeyScan::Refused(SshFailure::Unreachable),
                _
            ))
        ),
        "a refused destination is not a refused scan",
    )
}

/// 9d: the Trust reply reads the fingerprints under the key's pin name.
#[test]
fn yt_9d_the_trust_reply_reads_under_the_key_pin_name() -> Row {
    let arm = include_str!("../setup.rs");
    check(
        arm.contains("store.fingerprints_named(key.pin_name())"),
        "the Trust arm does not read under key.pin_name()",
    )?;
    let root = ok(Root::new("yt9d"))?;
    ok(save_pinned(&root, &[(WORK_PRO, K1)]))?;
    ok(root
        .store()
        .save_host(ALIASED, None, Some(&ok(options(&[], Some(ALIAS)))?), None))?;
    check(
        matches!(
            root.store()
                .fingerprints_named(&ok(pin_name("100.126.36.47"))?),
            Err(Error::UntrustedHost)
        ),
        "the own name of an aliased host has keys",
    )?;
    check(
        ok(root.store().fingerprints(ALIASED))? == shown(&root, ALIAS)?,
        "an aliased host's fingerprints are not the alias's",
    )
}

/// 9f (F-9): options the commit would refuse never reach the scanner.
fn row_9f(root: &Root) -> Row {
    let [a, b, c, d, e] = [
        "u@a.example",
        "u@b.example",
        "u@c.example",
        "u@d.example",
        "u@e.example",
    ];
    for (target, jumps) in [
        (a, vec![]),
        (b, vec![a]),
        (c, vec![b]),
        (d, vec![c]),
        (e, vec![]),
    ] {
        ok(root
            .store()
            .save_host(target, None, Some(&ok(options(&jumps, None))?), None))?;
    }
    let saved = ok(root.store().load_hosts())?;
    let calls = RefCell::new(Vec::new());
    // a through e makes d's route four jumps long.
    let pending = Pending::Typed(ok(options(&[e], None))?);
    let refused = scan(&saved, a.into(), &pending, scanner(root, &[K1], &calls));
    check(
        calls.borrow().is_empty(),
        "the scanner ran before the refusal",
    )?;
    check(
        refused.err().map(|e| e.to_string())
            == Some(
                "Saving this would make u@d.example's route longer than 3 jumps; the limit is 3."
                    .into(),
            ),
        "the refusal does not name the broken route",
    )
}

#[test]
fn yt_9f_a_refused_route_is_not_scanned() -> Row {
    row_9f(&ok(Root::new("yt9f"))?)
}

#[test]
fn yt_9f_nc_scanning_first_reaches_the_scanner() {
    let root = Root::new("yt9f-nc").map_err(|error| error.to_string());
    let failed = root.and_then(|root| mutants::with(Mutant::ScanFirst, || row_9f(&root)));
    assert_eq!(failed, Err("the scanner ran before the refusal".into()));
}

/// YT-7: the Load publishes every saved host before it replies, and an
/// empty table when the hosts cannot be read; `Reply::Hosts` reaches
/// `set_hosts`.
#[test]
fn yt_7_the_load_publishes_before_it_replies() -> Row {
    published::take();
    let failed = load_reply(Err(Error::Ssh("no container".into())));
    check(failed.is_err(), "a Load without a store answered")?;
    check(
        only_empty(published::take()),
        "no empty table after a store error",
    )?;

    let root = ok(Root::new("yt7"))?;
    let path = root.0.join("yebisu-hosts.json");
    ok(fs::write(&path, b"{not json").map_err(Into::into))?;
    check(
        load_reply(Ok(root.store())).is_err(),
        "a broken file loaded",
    )?;
    check(
        only_empty(published::take()),
        "no empty table after a decode error",
    )?;

    ok(fs::write(&path, include_bytes!("fixtures/hosts-v1-routes.json")).map_err(Into::into))?;
    let reply = load_reply(Ok(root.store()));
    let tables = published::take();
    let saved = ok(root.store().load_hosts())?;
    check(
        tables.len() == 1
            && tables[0]
                .iter()
                .map(|(target, _)| target)
                .eq(saved.targets.iter()),
        "the Load did not publish every saved host",
    )?;
    let mut setup = Setup::default();
    setup.apply(reply);
    check(
        setup
            .saved_options(BOX)
            .is_some_and(|options| options.jumps == ["sh1@pro-dev.home.local"]),
        "Reply::Hosts did not reach set_hosts",
    )?;
    // Every commit publishes the table it wrote.
    ok(root.store().save_host("u@new.example", None, None, None))?;
    let tables = published::take();
    check(
        tables.len() == 1
            && tables[0]
                .iter()
                .any(|(target, _)| target == "u@new.example"),
        "a commit did not publish after its write",
    )?;
    check(
        routes::table(&saved).is_ok_and(|table| table.len() == 3),
        "the fixture's table is not three hosts",
    )
}

/// Issue 129: a host whose sshd listens on another port, typed in Add host.
#[test]
fn issue_129_a_typed_port_is_the_port_that_is_scanned() -> Row {
    let root = ok(Root::new("issue129"))?;
    let saved = ok(root.store().load_hosts())?;
    let mut flow = AddHostFlow::default();
    check(flow.edit_host("xiaoxin@192.168.1.5:4396"), "typed")?;
    let target = flow.begin_scan().ok_or("the typed host can be scanned")?;
    let calls = RefCell::new(Vec::new());
    let options = flow.scanned_options.clone().ok_or("default options")?;
    let reply = ok(scan(
        &saved,
        target.clone(),
        &Pending::Typed(options.clone()),
        scanner(&root, &[K1], &calls),
    ))?;
    let calls = calls.into_inner();
    check(calls.len() == 1, "one scan")?;
    check(
        calls[0].target()
            == &Target {
                user: "xiaoxin".into(),
                host: "192.168.1.5".into(),
                port: 4396,
            },
        "the user, address and port as typed",
    )?;
    check(
        calls[0].pin_name().as_str() == "[192.168.1.5]:4396",
        "the key is pinned for that port",
    )?;
    let Reply::Scanned(scanned, _, HostKeyScan::New(_), fingerprint) = reply else {
        return Err("a new key is shown".into());
    };
    check(
        flow.finish_bound_scan(&scanned, &options, &ScanOutcome::New { fingerprint }),
        "the reply belongs to the typed host",
    )
}
