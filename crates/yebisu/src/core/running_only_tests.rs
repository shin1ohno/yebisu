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
