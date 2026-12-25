use super::*;
use std::time::Instant;

fn v4(last: u8) -> Option<IpAddr> {
    Some(Ipv4Addr::new(10, 0, 0, last).into())
}

fn wifi() -> NetworkPath {
    NetworkPath {
        v4: v4(1),
        ..NetworkPath::default()
    }
}

#[test]
fn a_path_is_new_when_it_returns_or_changes_and_never_when_it_goes() {
    let mut watch = PathWatch::default();
    assert!(!watch.take_new_way_out(), "nothing was looked up");
    let offline = NetworkPath::default();
    let cellular = NetworkPath {
        v4: v4(2),
        ..NetworkPath::default()
    };
    let vpn = NetworkPath {
        tailnet: v4(3),
        ..cellular
    };
    for (path, new) in [
        // The first answer is only what later ones are compared with.
        (wifi(), false),
        (wifi(), false),
        (offline, false),
        (offline, false),
        (wifi(), true),
        (wifi(), false),
        (cellular, true),
        (vpn, true),
    ] {
        watch.report(path);
        assert_eq!(watch.take_new_way_out(), new, "{path:?}");
    }
}

#[test]
fn a_renewed_ipv6_address_is_the_same_path() {
    let address = |text: &str| -> IpAddr { text.parse().unwrap_or_else(|e| panic!("{e}")) };
    assert_eq!(
        network(address("2001:db8:1:2:3:4:5:6")),
        network(address("2001:db8:1:2:aaaa::1"))
    );
    assert_ne!(
        network(address("2001:db8:1:2::1")),
        network(address("2001:db8:1:3::1"))
    );
}

#[test]
fn the_watch_keeps_the_latest_answer_and_ends_with_its_reader() {
    let watch = PathWatch::default();
    watch.watch(wifi, Duration::from_millis(1));
    let latest = Arc::downgrade(&watch.latest);
    let deadline = Instant::now() + Duration::from_secs(5);
    while watch
        .latest
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_none()
    {
        assert!(Instant::now() < deadline, "nothing was looked up");
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(watch);
    while latest.strong_count() > 0 {
        assert!(Instant::now() < deadline, "the watch outlived its reader");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!store(&latest, wifi));
}
