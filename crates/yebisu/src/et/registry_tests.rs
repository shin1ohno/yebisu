//! E2a, revocation and the registry of ET sessions. A session made under
//! other credential or trust revisions, or of a host whose ET setting
//! changed or that was removed, is killed and dropped. NC: with
//! `EtIgnoresRevisions` a session made under other revisions stays valid.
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
    let revisions = FakeRevisions::new((1, 1));
    let link = as_link(&FakeLink::new(true));
    let outside = generation();
    // Outside a link's dial nothing is registered.
    registry::register(
        &link,
        Arc::new(Guard::new(
            "registry-dial@invalid.test",
            (1, 1),
            revisions.reader(),
        )),
    );
    assert!(registry::carried(outside).is_none());
    let generation = generation();
    registry::dialing(generation, || {
        registry::register(
            &link,
            Arc::new(Guard::new(
                "registry-dial@invalid.test",
                (1, 1),
                revisions.reader(),
            )),
        );
    });
    assert!(registry::carried(generation).is_some());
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
