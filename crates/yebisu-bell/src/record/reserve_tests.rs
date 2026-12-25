use super::*;
use crate::testing::private_dir;
use std::path::PathBuf;

#[test]
fn the_room_is_there_until_it_is_needed_and_comes_back_later() {
    let folder = private_dir();
    let state = || StateDir::open(folder.path()).unwrap();
    let file = folder.path().join(FILE);
    let mut reserve = Reserve::new(state());
    assert!(!reserve.is_there() && !reserve.release());
    reserve.keep(0);
    assert!(reserve.is_there() && reserve.has_room_for_others());
    assert_eq!(std::fs::metadata(&file).unwrap().len(), SIZE as u64);
    assert!(Reserve::new(state()).is_there());

    assert!(reserve.release());
    assert!(!file.exists() && !reserve.release());
    assert!(!reserve.has_room_for_others());
    // Not at once, or it would take the room that it has just given back.
    reserve.keep(AGAIN_MS - 1);
    assert!(!reserve.is_there());
    reserve.keep(AGAIN_MS);
    assert!(reserve.is_there());
}

#[test]
fn only_a_full_disk_is_worth_the_reserve() {
    let error = |kind: std::io::ErrorKind| crate::Error::File {
        action: "append to",
        path: PathBuf::new(),
        source: kind.into(),
    };
    assert!(is_full(&error(std::io::ErrorKind::StorageFull)));
    assert!(!is_full(&error(std::io::ErrorKind::PermissionDenied)));
    assert!(!is_full(&crate::Error::Busy));
    let full = std::io::Error::from_raw_os_error(rustix::io::Errno::NOSPC.raw_os_error());
    assert_eq!(full.kind(), std::io::ErrorKind::StorageFull);
}
