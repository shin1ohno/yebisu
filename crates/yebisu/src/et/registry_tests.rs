//! E2a, revocation and the registry of ET sessions. A session made under
//! other credential or trust revisions, or of a host whose ET setting
//! changed or that was removed, is killed and dropped. NC: with
//! `EtIgnoresRevisions` a session made under other revisions stays valid.
//! Review N2: a registration after a revocation of its host, or under
//! other revisions, is refused (NC `EtRegistersRevoked`).
use super::{
    registry::{self, Guard},
    seam::{Link, Watch},
    test_support::{FakeLink, FakeRevisions},
};
use crate::hosts::mutants::{self, Mutant};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// A generation no other test uses: link generations are unique in the
/// process, and these start far above any a test reaches.
fn generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
    NEXT.fetch_add(1, Ordering::AcqRel)
}

fn as_link(link: &Arc<FakeLink>) -> Arc<dyn Link> {
    link.clone()
}

/// A changed trust revision: whether the check refuses and kills.
fn changed_revisions_kill() -> bool {
    let revisions = FakeRevisions::new((3, 7));
    let link = FakeLink::new(true);
    let dyn_link = as_link(&link);
    let guard = Arc::new(Guard::new(
        "registry-revisions@invalid.test",
        (3, 7),
        revisions.reader(),
    ));
    let generation = generation();
    registry::insert(generation, &dyn_link, guard);
    let Some(carried) = registry::carried(generation) else {
        return false;
    };
    let before = carried.check();
    revisions.set(Some((3, 8)));
    let after = carried.check();
    before && !after && link.kills() == 1 && !carried.guard.may_reconnect()
}

#[test]
fn e2a_a_changed_trust_revision_kills_the_session_on_its_check() {
    assert!(changed_revisions_kill());
}

#[test]
fn e2a_nc_ignoring_revisions_keeps_the_session() {
    assert!(!mutants::with(
        Mutant::EtIgnoresRevisions,
        changed_revisions_kill
    ));
}

#[test]
fn e2a_unknown_revisions_are_not_valid() {
    let revisions = FakeRevisions::new((1, 1));
    let guard = Guard::new("registry-unknown@invalid.test", (1, 1), revisions.reader());
    assert!(guard.valid());
    revisions.set(None);
    assert!(!guard.valid());
}

#[test]
fn e2a_revoking_a_host_kills_its_sessions_only() {
    let revisions = FakeRevisions::new((1, 1));
    let mine = FakeLink::new(true);
    let other = FakeLink::new(true);
    let (mine_dyn, other_dyn) = (as_link(&mine), as_link(&other));
    let (first, second) = (generation(), generation());
    let guard = |host| Arc::new(Guard::new(host, (1, 1), revisions.reader()));
    registry::insert(first, &mine_dyn, guard("registry-revoke@invalid.test"));
    registry::insert(second, &other_dyn, guard("registry-keep@invalid.test"));
    registry::revoke_host("registry-revoke@invalid.test");
    assert_eq!(mine.kills(), 1);
    assert_eq!(other.kills(), 0);
    assert!(registry::carried(first).is_none());
    assert!(registry::carried(second).is_some());
}

#[test]
fn e2a_a_dial_registers_its_session_under_its_links_generation_only() {
    let host = "registry-dial@invalid.test";
    let revisions = FakeRevisions::new((1, 1));
    let link = as_link(&FakeLink::new(true));
    let outside = generation();
    // Outside a link's dial nothing is registered.
    assert_eq!(
        registry::register(
            &link,
            Arc::new(Guard::new(host, (1, 1), revisions.reader())),
            registry::epoch(host),
        ),
        Ok(None)
    );
    assert!(registry::carried(outside).is_none());
    let generation = generation();
    let registered = registry::dialing(generation, || {
        registry::register(
            &link,
            Arc::new(Guard::new(host, (1, 1), revisions.reader())),
            registry::epoch(host),
        )
    });
    assert_eq!(registered, Ok(Some(generation)));
    assert!(registry::carried(generation).is_some());
}

/// Review N2, at the registry: a registration whose epoch a revocation of
/// its host moved on, or whose revisions changed, is refused and revokes its
/// guard; one taken after the revocation registers.
fn refused_after_a_revocation(host: &str) -> Result<(), String> {
    let revisions = FakeRevisions::new((1, 1));
    let link = as_link(&FakeLink::new(true));
    let register = |epoch: registry::Epoch| {
        let guard = Arc::new(Guard::new(host, (1, 1), revisions.reader()));
        let generation = generation();
        let registered = registry::dialing(generation, || {
            registry::register(&link, guard.clone(), epoch)
        });
        (registered, guard, generation)
    };
    let before = registry::epoch(host);
    registry::revoke_host(host);
    let (registered, guard, generation) = register(before);
    if registered != Err(registry::Revoked) || registry::carried(generation).is_some() {
        return Err("registered after the revocation".into());
    }
    if guard.may_reconnect() {
        return Err("the refused session may reconnect".into());
    }
    let (registered, _, generation) = register(registry::epoch(host));
    if registered != Ok(Some(generation)) {
        return Err("a dial after the revocation was refused".into());
    }
    revisions.set(Some((1, 2)));
    let (registered, _, generation) = register(registry::epoch(host));
    if registered != Err(registry::Revoked) || registry::carried(generation).is_some() {
        return Err("registered under other revisions".into());
    }
    Ok(())
}

#[test]
fn n2_a_registration_after_a_revocation_is_refused() {
    assert_eq!(
        refused_after_a_revocation("registry-n2@invalid.test"),
        Ok(())
    );
}

#[test]
fn n2_nc_registering_without_the_check_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::EtRegistersRevoked, || {
            refused_after_a_revocation("registry-n2-nc@invalid.test")
        }),
        Err("registered after the revocation".into())
    );
}

#[test]
fn e2a_an_entry_dies_with_its_session() {
    let revisions = FakeRevisions::new((1, 1));
    let link = as_link(&FakeLink::new(true));
    let generation = generation();
    registry::insert(
        generation,
        &link,
        Arc::new(Guard::new(
            "registry-weak@invalid.test",
            (1, 1),
            revisions.reader(),
        )),
    );
    drop(link);
    assert!(registry::carried(generation).is_none());
}

#[test]
fn e3_an_abandoned_session_is_killed_and_its_host_dials_ssh_once() {
    let revisions = FakeRevisions::new((1, 1));
    let link = FakeLink::new(true);
    let dyn_link = as_link(&link);
    let generation = generation();
    let host = "registry-abandon@invalid.test";
    registry::insert(
        generation,
        &dyn_link,
        Arc::new(Guard::new(host, (1, 1), revisions.reader())),
    );
    assert!(registry::abandon(generation));
    assert_eq!(link.kills(), 1);
    assert!(registry::carried(generation).is_none());
    assert!(registry::take_lost(host));
    assert!(!registry::take_lost(host), "only the next dial is SSH");
    assert!(!registry::abandon(generation), "abandoned twice");
}
