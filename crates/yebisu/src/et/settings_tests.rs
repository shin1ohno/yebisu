//! E2b: the per-host ET setting. A host without one, and a file that does
//! not decode, dial SSH; a change of the setting revokes the host's running
//! sessions. Destination limit: a host saved before the limit existed reads
//! as Tailscale only (NC `EtLimitByDefault`), no limit round-trips, and a
//! change of the limit alone is saved and revokes the host's sessions.
//! Optional destination: a host set to no limit without one loads back
//! (NC `EtEmptyRefused`), Tailscale only without one refuses the file, and
//! typing or clearing the destination is saved and revokes.
use super::{
    destination::{Destination, DestinationError, HostEt, Limit},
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
    HostEt::at(destination, limit)
}

/// No limit without a destination of its own.
fn own_address() -> HostEt {
    HostEt::new(None, Limit::Any)
        .unwrap_or_else(|error| panic!("no limit without a destination: {error:?}"))
}

/// The destination saved for `target` in `root`, as text.
fn destination_text(root: &Path, target: &str) -> Option<String> {
    settings::host_in(root, target).and_then(|et| {
        et.destination()
            .map(|destination| destination.as_str().to_owned())
    })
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
            .map(|et| (et.destination().map(Destination::as_str), et.limit())),
        Some((Some("pro-dev.tail.ts.net"), Limit::Tailscale))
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
        // Only no limit goes without a destination, and an empty one is
        // written as no key.
        br#"{"version":1,"hosts":{"dev@h":{}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"limit":"tailscale"}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":"","limit":"any"}}}"#,
        br#"{"version":1,"hosts":{"dev@h":{"destination":null,"limit":"any"}}}"#,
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
    let limit = decoded.host("dev@h").map(HostEt::limit);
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
        decoded.host("dev@h").map(HostEt::limit),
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
        settings::host_in(&root, host).map(|et| et.limit()),
        Some(Limit::Any),
        "the limit alone was not saved"
    );
    assert_eq!(link.kills(), 1, "the running session survived the change");
    settings::forget(&root, host);
}

/// A file with a host set to no limit and no destination of its own.
const OWN_ADDRESS: &[u8] = br#"{"version":1,"hosts":{"dev@h.lan":{"limit":"any"}}}"#;

/// The row: a host set to no limit without a destination reads back as
/// such, and is written back as it was.
fn own_address_loads_back() -> Result<(), String> {
    let decoded = EtSettings::decode(OWN_ADDRESS).map_err(|error| format!("decode: {error}"))?;
    let read = decoded
        .host("dev@h.lan")
        .map(|et| (et.destination().cloned(), et.limit()));
    if read != Some((None, Limit::Any)) {
        return Err(format!("read {read:?}"));
    }
    if json(decoded.encode().as_bytes()) != json(OWN_ADDRESS) {
        return Err("the entry is not written back as it was".into());
    }
    Ok(())
}

#[test]
fn optional_a_host_set_to_no_limit_without_a_destination_loads_back() {
    assert_eq!(own_address_loads_back(), Ok(()));
    // From the file too: no file rejection, and the host keeps its setting.
    let root = root("optional-load");
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("dir: {error}"));
    std::fs::write(root.join(FILE), OWN_ADDRESS).unwrap_or_else(|error| panic!("write: {error}"));
    assert_eq!(settings::host_in(&root, "dev@h.lan"), Some(own_address()));
}

#[test]
fn optional_nc_an_empty_destination_refused_fails_the_load_row() {
    let refused = mutants::with(Mutant::EtEmptyRefused, own_address_loads_back);
    assert!(
        refused
            .as_ref()
            .is_err_and(|error| error.starts_with("decode: ")),
        "{refused:?}"
    );
}

/// A running ET session of `host`, registered as `generation`.
fn running_session(host: &str, generation: u64) -> Arc<FakeLink> {
    let revisions = FakeRevisions::new((1, 1));
    let link = FakeLink::new(true);
    let dyn_link: Arc<dyn Link> = link.clone();
    registry::insert(
        generation,
        &dyn_link,
        Arc::new(Guard::new(host, (1, 1), revisions.reader())),
    );
    link
}

#[test]
fn optional_typing_or_clearing_the_destination_is_saved_and_revokes_the_hosts_sessions() {
    let root = root("optional-change");
    let host = "settings-optional@invalid.test";
    let named = with_limit("box.lan", Limit::Any);
    settings::change(&root, host, Some(named.clone()))
        .unwrap_or_else(|error| panic!("change: {error}"));
    // Cleared: the host's own address from now on.
    let cleared = running_session(host, u64::MAX - 9);
    settings::change(&root, host, Some(own_address()))
        .unwrap_or_else(|error| panic!("change: {error}"));
    assert_eq!(
        settings::host_in(&root, host),
        Some(own_address()),
        "the cleared destination was not saved"
    );
    assert_eq!(cleared.kills(), 1, "clearing left the session running");
    // Typed again.
    let typed = running_session(host, u64::MAX - 10);
    settings::change(&root, host, Some(named.clone()))
        .unwrap_or_else(|error| panic!("change: {error}"));
    assert_eq!(settings::host_in(&root, host), Some(named));
    assert_eq!(typed.kills(), 1, "typing left the session running");
    settings::forget(&root, host);
}

#[test]
fn optional_tailscale_only_without_a_destination_is_not_a_setting() {
    assert_eq!(
        HostEt::new(None, Limit::Tailscale),
        Err(DestinationError::Empty)
    );
    assert_eq!(own_address().destination(), None);
    assert_eq!(own_address().limit(), Limit::Any);
}

#[test]
fn optional_nc_an_empty_destination_refused_under_no_limit() {
    assert_eq!(
        mutants::with(Mutant::EtEmptyRefused, || HostEt::new(None, Limit::Any)),
        Err(DestinationError::Empty)
    );
}
