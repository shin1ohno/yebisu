use super::*;
use crate::device_check::bench_tests::{self, scratch};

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

/// Writes a file of saved hosts, and returns where.
fn hosts_in(name: &str, hosts: &[&str]) -> PathBuf {
    let root = scratch(name);
    let text = serde_json::json!({"version": 1, "targets": hosts, "selected": hosts[0],
        "names": {}});
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(root.join("yebisu-hosts.json"), text.to_string())
        .unwrap_or_else(|e| panic!("{e}"));
    root
}

/// The rows of the sheet are the saved hosts, one for one, and all that is told of
/// them is a mark.
#[test]
fn the_rows_of_the_sheet_are_the_saved_hosts() {
    let of = |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).into()).collect() };
    let root = hosts_in("listed", &["me@one.example", "me@two.example"]);
    let painted = of(&["me@one.example", "h1@practice.invalid", "me@two.example"]);
    let good = listed(&root, Some(&painted), None);
    let good = good.unwrap_or_else(|e| panic!("{e}"));
    assert!(
        good.starts_with(MARK) && !good.contains("example"),
        "{good}"
    );
    for (wrong, why) in [
        (Some(of(&["me@one.example"])), "one is missing"),
        (
            Some(of(&["me@two.example", "me@one.example"])),
            "another order",
        ),
        (
            Some(of(&["me@one.example", "me@two.example", "me@x"])),
            "one too many",
        ),
        (None, "no sheet"),
    ] {
        let found = listed(&root, wrong.as_deref(), None);
        let found = found.err().unwrap_or_else(|| panic!("{why}"));
        assert!(!found.to_string().contains("example"), "{found}");
    }
    // Another list has another mark.
    let other = hosts_in("listed-other", &["me@one.example"]);
    let other = saved(&other).and_then(|saved| told(&saved, None));
    assert_ne!(other.ok(), Some(good));
}

/// Results are in the repository. Whoever reads the mark there and guesses the one saved
/// address of a home network cannot try whether he is right.
#[test]
fn a_mark_does_not_betray_an_address_that_is_guessed() {
    let sessions = scratch("guessed");
    let at = |name: &str| {
        let catalog = bench_tests::catalog();
        let gesture = catalog.gestures[0].clone();
        let dir = sessions.join(name);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        files::Place::new(dir, std::sync::Arc::new(catalog), &gesture, 0, 0)
    };
    let place = at("20270101T000000Z");
    let saved = vec!["me@192.168.1.20".to_owned()];
    let told = |saved: &[String], place: &files::Place| {
        told(saved, Some(place)).unwrap_or_else(|e| panic!("{e}"))
    };
    let here = told(&saved, &place);
    let guess = key::mark("20270101T000000Z", saved.join("\n").as_bytes());
    assert_ne!(here, format!("{MARK}{guess}"));
    // The same list is known again, also by the next process.
    assert_eq!(told(&saved, &at("20270101T000000Z")), here);
    assert_ne!(told(&["me@192.168.1.21".to_owned()], &place), here);
    assert_ne!(told(&saved, &at("20270102T000000Z")), here);
    let _ = std::fs::remove_dir_all(sessions);
}

/// The sheet on the screen, and its rows as they are painted.
#[gpui::test]
fn the_sheet_tells_which_hosts_it_paints(cx: &mut gpui::TestAppContext) {
    use crate::device_check::recorder::rig::{Rig, h1};
    let mut rig = Rig::new(cx, &h1());
    rig.ui(|this, _, cx| {
        this.setup.hosts = vec!["me@one.example".into(), h1()];
        cx.notify();
    });
    rig.frame();
    assert_eq!(
        recorder::listed_hosts(),
        None,
        "the sidebar is no such list"
    );
    rig.ui(|this, _, cx| {
        this.open_hosts(cx);
    });
    rig.frame();
    assert_eq!(
        recorder::listed_hosts(),
        Some(vec!["me@one.example".to_owned(), h1()])
    );
    let record = serde_json::to_string(&rig.events()).unwrap_or_default();
    assert!(!record.contains("one.example"), "{record}");
}

/// Only the key that the host was made with is the right one, and none is open.
#[test]
fn the_trusted_key_is_the_prepared_hosts() {
    let root = hosts_in("trusted", &["me@192.168.1.9:4022"]);
    let made = |key: &str| {
        Some(prepared::Prepared {
            x1: "me@192.168.1.9:4022".into(),
            x1_key: key.into(),
            ..Default::default()
        })
    };
    assert!(matches!(trusted(&root, None, true), Finding::Open(_)));
    assert!(matches!(
        trusted(&root, made("SHA256:abc"), true),
        Finding::Open(_)
    ));
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIETrj0/ZWvA5iEtyjf3fzDfKvK98dOM28JCS8Cq5uKYg";
    let name = hosts::routes::pin_name(
        &hosts::Store { root: root.clone() }
            .load_hosts()
            .unwrap_or_else(|e| panic!("{e}")),
        "me@192.168.1.9:4022",
    );
    let name = name.unwrap_or_else(|e| panic!("{e}"));
    let pins = root.join("ssh/known_hosts");
    std::fs::create_dir_all(root.join("ssh")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&pins, format!("{} {key}\n", name.as_str())).unwrap_or_else(|e| panic!("{e}"));
    let pinned = hosts::Store { root: root.clone() }.fingerprints("me@192.168.1.9:4022");
    let pinned = pinned.unwrap_or_else(|e| panic!("{e}"));
    let own = pinned.split_whitespace().last().unwrap_or_default();
    assert!(trusted(&root, made(own), true).is_good());
    bad(&trusted(&root, made("SHA256:other"), true), "another key");
    bad(&trusted(&root, made(""), true), "another key");
}
