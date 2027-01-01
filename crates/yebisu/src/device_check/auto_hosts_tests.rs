use super::*;
use crate::device_check::bench_tests::scratch;

#[track_caller]
fn bad(found: &Finding, says: &str) {
    assert!(
        matches!(found, Finding::Bad(why) if why.contains(says)),
        "{found:?}, not {says}"
    );
}

#[test]
fn a_key_from_the_home_network_needs_the_permission() {
    let of = |typed: &str| local_network(typed, true, "finished");
    for typed in [
        "me@192.168.1.20",
        "me@10.0.0.5:2222",
        "me@172.16.9.1",
        "me@[fd00::1]:22",
    ] {
        let found = of(typed);
        assert!(found.is_good(), "{typed}: {found:?}");
        assert!(
            !found.text().contains("192") && !found.text().contains("me@"),
            "{found:?}"
        );
    }
    // None of these needs it, so they say nothing of it.
    for typed in [
        "me@127.0.0.1",
        "me@100.100.1.1",
        "me@203.0.113.9",
        "me@host.example",
        "",
    ] {
        assert!(matches!(of(typed), Finding::Open(_)), "{typed}");
    }
    let home = "me@192.168.1.20";
    bad(&local_network(home, false, "finished"), "no host key");
    bad(
        &local_network(home, true, "waiting for permission"),
        "waiting",
    );
    bad(&local_network(home, true, "unavailable"), "unavailable");
}

#[test]
fn a_path_is_compared_byte_for_byte_and_never_told() {
    let path = "/srv/check me/a--b.toml";
    assert_eq!(
        same_path(Some(path), Some(path)),
        Finding::Good("equal".into())
    );
    let dash = same_path(Some(path), Some("/srv/check me/a\u{2013}b.toml"));
    bad(&dash, "from byte 16 on");
    assert!(!dash.text().contains("srv"));
    bad(
        &same_path(Some(path), Some("/srv/check me/a--b.toml ")),
        "from byte 24 on",
    );
    assert!(matches!(same_path(None, Some(path)), Finding::Open(_)));
    assert!(matches!(same_path(Some(path), None), Finding::Open(_)));
}

#[test]
fn no_other_saved_host_shares_the_pin() {
    let root = scratch("auto-pins");
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    let save = |hosts: &[&str]| {
        let text = serde_json::json!({"version": 1, "targets": hosts, "selected": hosts[0],
            "names": {}});
        std::fs::write(root.join("yebisu-hosts.json"), text.to_string())
            .unwrap_or_else(|error| panic!("{error}"));
    };
    let of = |target: &str| same_pin(&root, target).map_err(|error| error.to_string());
    save(&["me@one.example", "me@two.example"]);
    assert!(of("me@one.example").is_ok());
    // Another login on the same machine has the same host key.
    save(&["me@one.example", "you@one.example", "me@two.example"]);
    let shared = of("me@one.example").err().unwrap_or_default();
    assert!(
        shared.contains("2 saved hosts share") && !shared.contains("one.example"),
        "{shared}"
    );
    let gone = of("me@three.example").err().unwrap_or_default();
    assert!(gone.contains("not saved"), "{gone}");
    let practice = of(&practice::address("h1")).err().unwrap_or_default();
    assert!(practice.contains("no saved host"), "{practice}");
    let _ = std::fs::remove_dir_all(root);
}
