//! E2a, mitigation 4: three server-side cuts within ten minutes pin a host
//! to SSH until the app exits. NC: with `EtIgnoresCuts` no number of cuts
//! pins it.
use super::{
    pinning::{CUTS, Ledger, WINDOW},
    registry::Guard,
    seam::Watch,
    test_support::FakeRevisions,
};
use crate::hosts::mutants::{self, Mutant};
use std::time::{Duration, SystemTime};

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000 + seconds)
}

/// Three cuts a minute apart: whether the third pins the host.
fn three_cuts_pin() -> bool {
    let mut ledger = Ledger::new();
    let early = ledger.cut("h", at(0)) || ledger.cut("h", at(60));
    let third = ledger.cut("h", at(120));
    !early && third && ledger.pinned("h")
}

#[test]
fn e2a_the_third_cut_within_the_window_pins_the_host() {
    assert_eq!(CUTS, 3);
    assert_eq!(WINDOW, Duration::from_secs(600));
    assert!(three_cuts_pin());
}

#[test]
fn e2a_nc_ignoring_cuts_never_pins() {
    assert!(!mutants::with(Mutant::EtIgnoresCuts, three_cuts_pin));
}

#[test]
fn e2a_cuts_spread_wider_than_the_window_do_not_pin() {
    let mut ledger = Ledger::new();
    assert!(!ledger.cut("h", at(0)));
    assert!(!ledger.cut("h", at(400)));
    // The first cut is 600 s old here: it no longer counts.
    assert!(!ledger.cut("h", at(600)));
    assert!(!ledger.pinned("h"));
    assert!(ledger.cut("h", at(700)), "the cuts at 400, 600 and 700 pin");
}

#[test]
fn e2a_a_pin_is_per_host_and_lasts() {
    let mut ledger = Ledger::new();
    for second in [0, 1, 2] {
        ledger.cut("a", at(second));
    }
    assert!(ledger.pinned("a"));
    assert!(!ledger.pinned("b"));
    assert!(ledger.cut("a", at(100_000)), "a pinned host stays pinned");
}

#[test]
fn e2a_the_watch_tells_the_client_to_stop_at_the_third_cut() {
    let revisions = FakeRevisions::new((1, 1));
    let guard = Guard::new("pinning-watch@invalid.test", (1, 1), revisions.reader());
    assert!(guard.cut());
    assert!(guard.cut());
    assert!(guard.may_reconnect());
    assert!(!guard.cut(), "the third cut must stop the client");
    assert!(!guard.may_reconnect(), "a pinned host may not reconnect");
    assert!(super::pinning::pinned("pinning-watch@invalid.test"));
}
