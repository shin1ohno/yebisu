//! E2b: the per-host ET setting. A host without one, and a file that does
//! not decode, dial SSH; a change of the setting revokes the host's running
//! sessions. Destination limit: a host saved before the limit existed reads
//! as Tailscale only (NC `EtLimitByDefault`), no limit round-trips, and a
//! change of the limit alone is saved and revokes the host's sessions.
use super::{
    destination::{Destination, HostEt, Limit},
    registry::{self, Guard},
    seam::Link,
    settings::{self, EtSettings, FILE},
    test_support::{FakeLink, FakeRevisions},
};
use crate::hosts::mutants::{self, Mutant};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-et-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn parsed(text: &str) -> HostEt {
    with_limit(text, Limit::Tailscale)
}

fn with_limit(text: &str, limit: Limit) -> HostEt {
    let destination =
        Destination::parse(text).unwrap_or_else(|error| panic!("fixture {text}: {error:?}"));
    HostEt { destination, limit }
}

/// The destination saved for `target` in `root`, as text.
fn destination_text(root: &Path, target: &str) -> Option<String> {
    settings::host_in(root, target).map(|et| et.destination.as_str().to_owned())
}

#[test]
fn e2b_no_file_means_ssh_for_every_host() {
    let root = root("missing");
    assert_eq!(settings::load(&root).ok(), Some(EtSettings::default()));
    assert_eq!(settings::host_in(&root, "dev@pro-dev"), None);
}

#[test]
fn e2b_a_setting_round_trips_and_only_names_its_host() {
    let mut saved = EtSettings::default();
    saved.set("dev@pro-dev", Some(parsed("pro-dev.tail.ts.net")));
    let decoded = EtSettings::decode(saved.encode().as_bytes())
        .unwrap_or_else(|error| panic!("decode: {error}"));
    assert_eq!(decoded, saved);
    assert_eq!(
        decoded
            .host("dev@pro-dev")
            .map(|et| (et.destination.as_str(), et.limit)),
        Some(("pro-dev.tail.ts.net", Limit::Tailscale))
    );
    assert_eq!(decoded.host("dev@other"), None);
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
        br#"{"version":1,"hosts":{"dev@h":{"limit":"any"}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"h","limit":"none"}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"h","limit":"Any"}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"h","limit":1}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"h","limit":null}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"h","limit":"any","x":1}}}"#,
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
    assert_eq!(settings::host_in(&root, "dev@h"), None);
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
    assert_eq!(destination_text(&root, host), Some("100.64.0.9".to_owned()));
    assert_eq!(link.kills(), 1, "the running session survived the change");
    settings::forget(&root, host);
    assert_eq!(settings::host_in(&root, host), None);
}

/// A file a build before the limit wrote: a destination and nothing else.
const BEFORE_THE_LIMIT: &[u8] = br#"{"version":1,"hosts":{"dev@h":{"destination":"h.lan"}}}"#;

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).unwrap_or_else(|error| panic!("JSON: {error}"))
}

/// The row: a host saved before the limit existed reads as Tailscale only,
/// and is written back as it was, without a limit.
fn saved_before_reads_tailscale_only() -> Result<(), String> {
    let decoded =
        EtSettings::decode(BEFORE_THE_LIMIT).map_err(|error| format!("decode: {error}"))?;
    let limit = decoded.host("dev@h").map(|et| et.limit);
    if limit != Some(Limit::Tailscale) {
        return Err(format!("a host saved before the limit reads as {limit:?}"));
    }
    if json(decoded.encode().as_bytes()) != json(BEFORE_THE_LIMIT) {
        return Err("the entry is not written back as it was".into());
    }
    Ok(())
}

#[test]
fn limit_a_host_saved_before_the_limit_reads_as_tailscale_only() {
    assert_eq!(saved_before_reads_tailscale_only(), Ok(()));
}

#[test]
fn limit_nc_no_limit_by_default_fails_the_upgrade_row() {
    assert_eq!(
        mutants::with(Mutant::EtLimitByDefault, saved_before_reads_tailscale_only),
        Err("a host saved before the limit reads as Some(Any)".into())
    );
}

#[test]
fn limit_no_limit_round_trips_and_names_its_limit() {
    let mut saved = EtSettings::default();
    saved.set("dev@any", Some(with_limit("box.lan", Limit::Any)));
    saved.set("dev@tail", Some(parsed("box.tail.ts.net")));
    let encoded = saved.encode();
    assert_eq!(
        json(encoded.as_bytes()),
        serde_json::json!({
            "version": 1,
            "hosts": {
                "dev@any": { "destination": "box.lan", "limit": "any" },
                "dev@tail": { "destination": "box.tail.ts.net" }
            }
        })
    );
    let decoded =
        EtSettings::decode(encoded.as_bytes()).unwrap_or_else(|error| panic!("decode: {error}"));
    assert_eq!(decoded, saved);
    // A limit written out in full reads as itself.
    let explicit = br#"{"version":1,"hosts":{"dev@h":{"destination":"h","limit":"tailscale"}}}"#;
    let decoded = EtSettings::decode(explicit).unwrap_or_else(|error| panic!("decode: {error}"));
    assert_eq!(
        decoded.host("dev@h").map(|et| et.limit),
        Some(Limit::Tailscale)
    );
}

#[test]
fn limit_a_change_of_the_limit_alone_is_saved_and_revokes_the_hosts_sessions() {
    let root = root("limit-change");
    let host = "settings-limit@invalid.test";
    settings::change(&root, host, Some(parsed("box.tail.ts.net")))
        .unwrap_or_else(|error| panic!("change: {error}"));
    let revisions = FakeRevisions::new((1, 1));
    let link = FakeLink::new(true);
    let dyn_link: Arc<dyn Link> = link.clone();
    registry::insert(
        u64::MAX - 8,
        &dyn_link,
        Arc::new(Guard::new(host, (1, 1), revisions.reader())),
    );
    settings::change(&root, host, Some(with_limit("box.tail.ts.net", Limit::Any)))
        .unwrap_or_else(|error| panic!("change: {error}"));
    assert_eq!(
        settings::host_in(&root, host).map(|et| et.limit),
        Some(Limit::Any),
        "the limit alone was not saved"
    );
    assert_eq!(link.kills(), 1, "the running session survived the change");
    settings::forget(&root, host);
}
