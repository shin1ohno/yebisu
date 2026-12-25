use super::*;
use crate::{clock::SystemClock, testing::private_dir};

fn satellite(seed: u8) -> Satellite {
    Satellite {
        host: HostId::from_bytes([seed; 32]),
        name: format!("host {seed}"),
        joined_ms: 1,
    }
}

fn book(folder: &Path) -> Book {
    Book::load(&StateDir::open(folder).unwrap(), SystemClock::shared()).unwrap()
}

#[test]
fn the_list_outlives_the_program() {
    let folder = private_dir();
    let known = book(folder.path());
    let hosts = known.hosts();
    for seed in [1, 2] {
        let token = known.open().unwrap();
        known.enter(&token, satellite(seed)).unwrap();
        assert_eq!(*known.joined().borrow(), Some(satellite(seed)));
    }
    known.remove(&satellite(1).host).unwrap();
    assert!(known.remove(&satellite(1).host).is_err());
    assert_eq!(hosts.borrow().len(), 1);
    assert_eq!(book(folder.path()).list(), [satellite(2)]);
}

#[test]
fn a_code_lets_one_host_in_and_a_wrong_one_changes_nothing() {
    let folder = private_dir();
    let known = book(folder.path());
    let old = known.open().unwrap();
    let token = known.open().unwrap();
    for wrong in [&old, &[0; SECRET]] {
        assert_eq!(known.enter(wrong, satellite(1)), Err(Why::NoSuchCode));
    }
    assert_eq!(known.enter(&token, satellite(1)), Ok(()));
    assert_eq!(known.enter(&token, satellite(2)), Err(Why::NoSuchCode));
    let token = known.open().unwrap();
    known.close();
    assert_eq!(known.enter(&token, satellite(2)), Err(Why::NoSuchCode));
}

/// The hub itself is one of the hosts that a device can show.
#[test]
fn there_is_no_place_for_a_host_too_many() {
    let folder = private_dir();
    let known = book(folder.path());
    let mut full = 0;
    for seed in 1..=u8::try_from(MAX_HOSTS).unwrap() {
        let token = known.open().unwrap();
        match known.enter(&token, satellite(seed)) {
            Ok(()) => full = seed,
            Err(why) => assert_eq!(why, Why::Full),
        }
    }
    assert_eq!(usize::from(full), MAX_HOSTS - 1);
    // One that is there already may join again, under a new name.
    let token = known.open().unwrap();
    let renamed = Satellite {
        name: "new".to_owned(),
        ..satellite(1)
    };
    assert_eq!(known.enter(&token, renamed), Ok(()));
}

#[test]
fn a_damaged_list_is_an_error_and_no_empty_list() {
    let folder = private_dir();
    std::fs::write(folder.path().join(FILE), "{\"v\":2,\"hosts\":[]}").unwrap();
    let state = StateDir::open(folder.path()).unwrap();
    let error = Book::load(&state, SystemClock::shared()).err().unwrap();
    assert!(error.to_string().contains(FILE), "{error}");
}
