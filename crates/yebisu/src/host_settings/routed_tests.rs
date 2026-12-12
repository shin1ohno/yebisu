//! YT-8: a P15 read runs over the route its dial retained, its budget grows
//! by one allowance per jump, and an options write moves the trust revision
//! before and after it (C1.7, F-6).
use super::{Service, Status, jump_allowance};
use crate::{
    host_settings::{
        Error, FileState, State,
        authority::{self, ReadAuthority, Retained, trust_bumps_on_this_thread},
        collector::{Channel, Connector},
        test_support::{
            FakeChannel, HOST, PATH, TOML, key_seed, leaked_owner, selection, software_key, wait,
        },
    },
    hosts::pin_support::{K1, Root, host_key, options},
};
use herdr_ssh::{Leg, Pins, Route, Target};
use sheprd_client::ssh::{JUMP_ALLOWANCE, Resolved};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const JUMP: &str = "sh1@pro-dev.home.local";
const BOX: &str = "alex@box.home.local";

/// Records the jump hosts and the destination of every route it is asked
/// to exec over, and answers with the fixture file.
#[derive(Default)]
struct RouteConnector {
    routes: Mutex<Vec<(Vec<String>, String)>>,
}

impl Connector for RouteConnector {
    fn open(&self, authority: &ReadAuthority, _: &str) -> Result<Box<dyn Channel>, Error> {
        let jumps = authority
            .route()
            .jumps()
            .iter()
            .map(|leg| leg.target().host.clone())
            .collect();
        self.routes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((jumps, authority.target().host.clone()));
        Ok(Box::new(FakeChannel::exits(Some(0), TOML)))
    }
}

fn through_one_jump(host: &str) -> crate::Result<Retained> {
    let ssh = |error: herdr_ssh::Error| crate::Error::Ssh(error.to_string());
    let target = Target::parse(host).map_err(ssh)?;
    let leg = Leg::pinned(
        Target::parse(JUMP).map_err(ssh)?,
        &Pins::Keys(vec![host_key(K1)?]),
    )
    .map_err(ssh)?;
    Ok(Retained {
        host: host.to_owned(),
        resolved: Resolved {
            route: Route::through(vec![leg]).map_err(ssh)?,
            pin_name: target.pin_name(),
            target,
            pins: Pins::None,
        },
        key: software_key(key_seed(host)),
        credential_revision: 0,
        trust_revision: 0,
    })
}

fn finished(status: &Status) -> bool {
    matches!(status.state, State::Finished(_)) || status.unavailable.is_some()
}

#[test]
fn the_read_runs_over_the_retained_route() -> crate::Result<()> {
    let owner = leaked_owner();
    owner.retain(through_one_jump(HOST)?);
    assert!(owner.bind(HOST, 5));
    owner
        .select(selection(HOST, Some(PATH), true))
        .map_err(|error| crate::Error::Ssh(format!("{error:?}")))?;
    let connector = Arc::new(RouteConnector::default());
    let service = Service::new(owner, connector.clone());
    service.begin(5, Instant::now());
    let status = wait(&service, finished);
    assert!(
        matches!(&status.state, State::Finished(snapshot) if matches!(snapshot.file, FileState::Parsed(_))),
        "{status:?}"
    );
    let routes = connector
        .routes
        .lock()
        .map(|routes| routes.clone())
        .unwrap_or_default();
    assert_eq!(
        routes,
        [(
            vec!["pro-dev.home.local".to_owned()],
            "127.0.0.1".to_owned()
        )]
    );
    Ok(())
}

#[test]
fn the_budget_grows_by_one_allowance_per_jump() {
    assert_eq!(jump_allowance(0), Duration::ZERO);
    assert_eq!(jump_allowance(1), JUMP_ALLOWANCE);
    assert_eq!(jump_allowance(3), JUMP_ALLOWANCE * 3);
}

/// An options write bumps the trust revision around its write, so a dial
/// copy retained before it is never bound; a name-only write does not.
#[test]
fn an_options_write_moves_the_trust_revision_before_and_after() -> crate::Result<()> {
    let root = Root::new("yt8")?;
    let store = root.store();
    store.save_host(JUMP, None, None, None)?;
    store.save_host(BOX, None, None, None)?;
    let owner = authority::owner();
    let start = trust_bumps_on_this_thread();
    let (credential_revision, trust_revision) = owner
        .revisions()
        .map_err(|error| crate::Error::Ssh(format!("{error:?}")))?;
    let mut retained = through_one_jump(BOX)?;
    retained.credential_revision = credential_revision;
    retained.trust_revision = trust_revision;
    owner.retain(retained);
    store.save_host(BOX, None, Some(&options(&[JUMP], None)?), None)?;
    assert_eq!(trust_bumps_on_this_thread(), start + 2);
    assert!(
        !owner.bind(BOX, 1),
        "a copy from before the write was bound"
    );
    store.save_host(BOX, Some("Box"), None, None)?;
    assert_eq!(trust_bumps_on_this_thread(), start + 2);
    Ok(())
}
