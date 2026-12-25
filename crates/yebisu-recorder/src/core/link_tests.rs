use super::*;

const STARTED: Moment = Moment(1_000_000);

fn sit(version: &str, size: (u16, u16), created: u64) -> Seat {
    let settings = Settings::default();
    seat(
        Version::parse(version),
        false,
        STARTED,
        &settings,
        size,
        Moment(created),
    )
}

#[test]
fn a_core_that_would_resize_gets_a_guest_without_a_size() {
    let before = STARTED.0 - 60_000;
    assert_eq!(sit("0.1.13", (200, 120), before), Seat::Observer);
    let nobody = Seat::Guest { cols: 0, rows: 0 };
    assert_eq!(sit("0.1.13", (100, 30), before), nobody);
    // Made since the core started: somebody leads it.
    assert_eq!(sit("0.1.13", (100, 30), STARTED.0 + 60_000), Seat::Observer);
    // Too close to the start to tell.
    assert_eq!(sit("0.1.13", (100, 30), STARTED.0 + 500), nobody);
}

#[test]
fn a_changed_configuration_leaves_the_size_unexplained() {
    let settings = Settings {
        changed: Some(Moment(STARTED.0 + 90_000)),
        ..Settings::default()
    };
    let version = Version::parse("0.1.13");
    let created = Moment(STARTED.0 + 60_000);
    let found = seat(version, false, STARTED, &settings, (100, 30), created);
    assert_eq!(found, Seat::Guest { cols: 0, rows: 0 });
}

#[test]
fn newer_cores_let_only_typing_viewers_claim_the_size() {
    let before = STARTED.0 - 60_000;
    assert_eq!(sit("0.1.23", (100, 30), before), Seat::Observer);
    // Unknown ones get the size they already have.
    let same = Seat::Guest {
        cols: 100,
        rows: 30,
    };
    assert_eq!(sit("0.1.18", (100, 30), before), same);
    assert_eq!(sit("nightly", (100, 30), before), same);
    let settings = Settings::default();
    let offered = seat(None, true, STARTED, &settings, (100, 30), Moment(before));
    assert_eq!(offered, Seat::Observer);
}
