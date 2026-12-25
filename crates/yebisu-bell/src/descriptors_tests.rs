use super::*;

#[test]
fn hooks_and_the_record_keep_theirs() {
    assert_eq!(for_devices(4_096, 256), 256);
    assert_eq!(for_devices(1_024, 256), 256);
    // launchd's own limit, where it cannot be raised.
    assert_eq!(for_devices(256, 256), 48);
    assert_eq!(for_devices(100, 256), FEWEST);
    assert_eq!(for_devices(usize::MAX, 10), 10);
}

#[test]
fn a_shortage_passes_and_other_errors_do_not() {
    let error = |errno: Errno| io::Error::from_raw_os_error(errno.raw_os_error());
    assert!(is_short(&error(Errno::MFILE)) && is_short(&error(Errno::NFILE)));
    assert!(!is_short(&error(Errno::BADF)) && !is_short(&error(Errno::INVAL)));
    assert!(!is_short(&io::ErrorKind::Other.into()));
}

#[test]
fn the_limit_is_raised_as_far_as_it_goes() {
    let now = raise();
    let hard = getrlimit(Resource::Nofile).maximum.unwrap_or(u64::MAX);
    assert!(now as u64 >= hard.min(WANTED));
    assert_eq!(raise(), now);
}
