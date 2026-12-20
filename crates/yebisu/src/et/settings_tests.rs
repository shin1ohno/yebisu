//! E2b: the per-host ET setting. A host without one, and a file that does
//! not decode, dial SSH; a change of the setting revokes the host's running
//! sessions.
use super::{
    destination::Destination,
    registry::{self, Guard},
    seam::Link,
    settings::{self, EtSettings, FILE},
    test_support::{FakeLink, FakeRevisions},
};
use std::{path::PathBuf, sync::Arc};

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-et-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn parsed(text: &str) -> Destination {
    Destination::parse(text).unwrap_or_else(|error| panic!("fixture {text}: {error:?}"))
}

#[test]
fn e2b_no_file_means_ssh_for_every_host() {
    let root = root("missing");
    assert_eq!(settings::load(&root).ok(), Some(EtSettings::default()));
    assert_eq!(settings::destination_in(&root, "dev@pro-dev"), None);
}

#[test]
fn e2b_a_setting_round_trips_and_only_names_its_host() {
    let mut saved = EtSettings::default();
    saved.set("dev@pro-dev", Some(parsed("pro-dev.tail.ts.net")));
    let decoded = EtSettings::decode(saved.encode().as_bytes())
        .unwrap_or_else(|error| panic!("decode: {error}"));
    assert_eq!(decoded, saved);
    assert_eq!(
        decoded.destination("dev@pro-dev").map(Destination::as_str),
        Some("pro-dev.tail.ts.net")
    );
    assert_eq!(decoded.destination("dev@other"), None);
}

#[test]
fn e2b_a_file_that_does_not_decode_selects_nothing() {
    for bytes in [
        &b"{"[..],
        br#"{"version":2,"hosts":{}}"#,
        br#"{"version":1,"hosts":{},"extra":1}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"bad name"}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"h","port":1}}}"#,
        br#"{"version":1,"hosts":{"":{"destination":"h"}}}"#,
    ] {
        assert!(EtSettings::decode(bytes).is_err(), "{bytes:?} decoded");
    }
    let root = root("broken");
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("dir: {error}"));
    std::fs::write(
        root.join(FILE),
        br#"{"version":1,"hosts":{"dev@h":{"destination":"h","x":1}}}"#,
    )
    .unwrap_or_else(|error| panic!("write: {error}"));
    assert_eq!(settings::destination_in(&root, "dev@h"), None);
}

#[test]
fn e2b_a_change_is_saved_and_revokes_the_hosts_sessions() {
    let root = root("change");
    let host = "settings-change@invalid.test";
    let revisions = FakeRevisions::new((1, 1));
    let link = FakeLink::new(true);
    let dyn_link: Arc<dyn Link> = link.clone();
    registry::insert(
        u64::MAX - 7,
        &dyn_link,
        Arc::new(Guard::new(host, (1, 1), revisions.reader())),
    );
    settings::change(&root, host, Some(parsed("100.64.0.9")))
        .unwrap_or_else(|error| panic!("change: {error}"));
    assert_eq!(
        settings::destination_in(&root, host).map(|d| d.as_str().to_owned()),
        Some("100.64.0.9".to_owned())
    );
    assert_eq!(link.kills(), 1, "the running session survived the change");
    settings::forget(&root, host);
    assert_eq!(settings::destination_in(&root, host), None);
}
