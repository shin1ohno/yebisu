use super::*;
use std::{cell::Cell, path::PathBuf};

const HOST: &str = "me@box";

fn container(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-only-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root
}

fn running(spaces: &[&str]) -> Result<BTreeSet<String>> {
    Ok(spaces.iter().map(|space| (*space).to_owned()).collect())
}

#[test]
fn issue_2076_only_a_running_space_is_dialed_on_such_a_host() {
    let root = container("dialed");
    let asked = Cell::new(0);
    let dial = |spaces: &[&str]| {
        check(&root, HOST, "space-7", |host| {
            assert_eq!(host, HOST);
            asked.set(asked.get() + 1);
            running(spaces)
        })
    };
    assert!(dial(&[]).is_ok(), "off by default");
    assert_eq!(asked.get(), 0, "and then nothing is asked");

    assert!(set(&root, HOST, true).is_ok());
    let refused = dial(&["default"]).map_err(|error| error.to_string());
    assert!(refused.is_err_and(|text| text.contains("space-7 is not running on me@box")),);
    assert!(dial(&["default", "space-7"]).is_ok());
    assert_eq!(asked.get(), 2);
    let unreachable = check(&root, HOST, "space-7", |_| Err(Error::Ssh("away".into())));
    assert!(
        matches!(unreachable, Err(Error::Ssh(_))),
        "not known to run"
    );
    assert!(check(&root, "me@other", "default", |_| running(&[])).is_ok());

    assert!(set(&root, HOST, false).is_ok());
    assert!(dial(&[]).is_ok());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_damaged_list_starts_nothing_and_is_not_replaced() {
    let root = container("damaged");
    assert!(fs::create_dir_all(&root).is_ok());
    for body in [
        "",
        "{}",
        r#"{"version":1,"hosts":[1]}"#,
        r#"{"version":2,"hosts":[]}"#,
    ] {
        assert!(fs::write(root.join(FILE), body).is_ok());
        let dial = check(&root, HOST, "default", |_| running(&[]));
        assert!(matches!(dial, Err(Error::SpaceNotRunning { .. })), "{body}");
        assert!(set(&root, HOST, false).is_err(), "{body}");
        assert_eq!(
            fs::read_to_string(root.join(FILE)).ok().as_deref(),
            Some(body)
        );
    }
    let _ = fs::remove_dir_all(root);
}

/// The demo runs inside the app: there is no server to start and no host to
/// ask, so a damaged list, which counts as on, does not close it.
#[test]
fn a_damaged_list_leaves_the_demo_open() {
    let demo = yebisu_parity::demo::HOST;
    let root = container("damaged-demo");
    assert!(fs::create_dir_all(&root).is_ok());
    assert!(fs::write(root.join(FILE), "").is_ok());
    let asked =
        std::sync::Arc::new(|_: &str| Err(Error::Ssh("the demo has no host to ask".into())));
    fake::answer(demo, root.clone(), asked);
    let opened = admit(demo, "default");
    let _ = fs::remove_dir_all(root);
    assert!(opened.is_ok(), "{opened:?}");
}

fn save_hosts(root: &Path, targets: &[&str]) {
    let body = json!({"version": 1, "targets": targets, "selected": targets[0], "names": {}});
    let made = fs::create_dir_all(root)
        .and_then(|()| fs::write(root.join("yebisu-hosts.json"), body.to_string()));
    assert!(made.is_ok(), "{made:?}");
}

/// The person's own tap repairs a damaged list, and no other host is opened
/// up by it: what the list held is not known.
#[test]
fn issue_2076_a_tap_repairs_a_damaged_list_and_keeps_every_other_host_on() {
    let root = container("repaired");
    let on = |host: &str| choice(&root, host);
    let (yes, no) = (
        Choice {
            on: true,
            damaged: false,
        },
        Choice {
            on: false,
            damaged: false,
        },
    );
    for wanted in [false, true] {
        save_hosts(&root, &[HOST, "me@one", "me@two"]);
        assert!(fs::write(root.join(FILE), "{\"ver").is_ok());
        assert_eq!(
            on(HOST),
            Choice {
                on: true,
                damaged: true
            }
        );
        assert!(choose(&root, HOST, wanted).is_ok());
        assert_eq!(on(HOST), if wanted { yes } else { no });
        assert_eq!([on("me@one"), on("me@two")], [yes, yes]);
        let aside = fs::read_to_string(root.join(DAMAGED));
        assert_eq!(aside.ok().as_deref(), Some("{\"ver"));
    }
    // Which hosts to keep on is not known: nothing is replaced.
    assert!(fs::write(root.join(FILE), "{").is_ok());
    assert!(fs::write(root.join("yebisu-hosts.json"), "{").is_ok());
    assert!(choose(&root, HOST, false).is_err());
    assert_eq!(
        fs::read_to_string(root.join(FILE)).ok().as_deref(),
        Some("{")
    );
    // Neither is a list that is there but cannot be read.
    save_hosts(&root, &[HOST]);
    let unreadable =
        fs::remove_file(root.join(FILE)).and_then(|()| fs::create_dir(root.join(FILE)));
    assert!(unreadable.is_ok(), "{unreadable:?}");
    assert!(choose(&root, HOST, false).is_err());
    assert!(is_on(&root, HOST));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn issue_2076_the_refusal_says_where_the_choice_is() {
    let refused = Error::SpaceNotRunning {
        space: "default".into(),
        host: HOST.into(),
    };
    let text = refused.to_string();
    for part in ["Start it there", "Reconnect", LABEL, "in Edit host"] {
        assert!(text.contains(part), "{part}: {text}");
    }
}
