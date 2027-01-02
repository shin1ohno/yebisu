//! Removed devices, with real programs: on disks that fail, over restarts, and
//! at linked hosts.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use http_support::{Phone, eventually};
use link_support::{Asking, Fleet, Site, finishing, paired, press, way::Mode};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// What `yebisu-bell revoke` says, and whether all is well.
fn revoke(hub: &Site, name: &str) -> (String, bool) {
    let done = hub.host.command(["revoke", name]).output().unwrap();
    let text = [done.stdout, done.stderr].concat();
    (String::from_utf8(text).unwrap(), done.status.success())
}

/// `devices.json` of a host whose disk takes no new one.
struct Blocked {
    file: PathBuf,
    aside: PathBuf,
}

impl Blocked {
    fn of(site: &Site) -> Self {
        let file = site.host.state().join("devices.json");
        let aside = file.with_file_name("aside");
        fs::rename(&file, &aside).unwrap();
        fs::create_dir_all(file.join("full")).unwrap();
        Self { file, aside }
    }

    /// There is room again, and the file is the old one.
    fn free(self) {
        fs::remove_dir_all(&self.file).unwrap();
        fs::rename(&self.aside, &self.file).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_that_the_disk_refused_outlasts_a_restart() {
    let mut fleet = Fleet::new(&[]).await;
    let blocked = Blocked::of(&fleet.hub);
    // Each try says the truth, and the lost device can be named again.
    for _ in 0..2 {
        let (said, well) = revoke(&fleet.hub, "iPhone 1");
        assert!(!well && said.contains("does not have all of it"), "{said}");
    }
    assert_eq!(fleet.hub.host.json("devices").0, json!([]));
    let (status, well) = fleet.hub.host.json("status");
    assert!(!well);
    assert_eq!(status["unfinished"][0]["name"], "iPhone 1");
    assert_eq!(status["unfinished"][0]["lasts"], true);

    fleet.hub.stop("KILL");
    blocked.free();
    fleet.hub.start();
    assert_eq!(fleet.hub.host.json("devices").0, json!([]));
    let (status, _) = fleet.hub.host.json("status");
    assert_eq!(status["left_out"], json!(["iPhone 1"]));
    let proof = fleet.phone.proof(&fleet.phone.everyday, &[]).await;
    let refused = fleet.phone.client.post("/v1/session", &proof).await;
    assert_eq!(refused.status, 401);
    let state = fleet.hub.host.state();
    eventually("the store is put right", || {
        let stored = fs::read_to_string(state.join("devices.json")).unwrap();
        !stored.contains("iPhone 1")
    })
    .await;
    let lines = fleet.hub.host.events();
    let revoked = lines.iter().filter(|line| *line == "device_revoked");
    assert_eq!(revoked.count(), 1);
}

/// An answer that has left cannot be called back, so the command names the host
/// where it may still take effect.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_does_not_confirm_is_named() {
    let mut fleet = Fleet::new(&["mini"]).await;
    let _second = paired(&fleet.hub, 7).await;
    let _third = paired(&fleet.hub, 8).await;
    let (said, well) = revoke(&fleet.hub, "iPhone 8");
    assert!(
        well && !said.contains("mini"),
        "it confirms at once: {said}"
    );

    let asking = Asking::new(&fleet.satellites[0].host.state(), "echo still");
    let card = fleet.card("echo still").await;
    let answer = json!(press(&fleet.phone, &card, "allow", 1));
    fleet.ways[0].set(Mode::Frozen);
    let agent = tokio::spawn(finishing(asking));
    let client = fleet.phone.client.clone();
    let pressing = tokio::spawn(async move { client.post("/v1/answer", &answer).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (said, well) = revoke(&fleet.hub, "iPhone 1");
    assert!(!well && said.contains("NOT CONFIRMED by mini"), "{said}");
    fleet.ways[0].set(Mode::Open);
    // It came over in time or not; either way the phone can do nothing new.
    pressing.await.unwrap();
    fleet.satellites[0].stop("TERM");
    agent.await.unwrap();

    // By then nothing can be on its way there any more.
    tokio::time::sleep(Duration::from_secs(15)).await;
    let (said, well) = revoke(&fleet.hub, "iPhone 7");
    assert!(well && said.contains("Not connected: mini"), "{said}");
}

/// Everything that a backup would have.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to.join("record")).unwrap();
    fs::copy(from.join("devices.json"), to.join("devices.json")).unwrap();
    for file in fs::read_dir(from.join("record")).unwrap() {
        let file = file.unwrap();
        let name = file.file_name();
        if name.to_string_lossy().ends_with(".jsonl") {
            fs::copy(file.path(), to.join("record").join(name)).unwrap();
        }
    }
}

/// Whether `site` lets the device answer; `None` when it does not know it.
fn counts(site: &Site, device: &Phone) -> Option<bool> {
    let all = site.host.json("devices").0;
    let mut all = all.as_array().unwrap().iter();
    let known = all.find(|known| known["device"] == json!(device.device))?;
    Some(known["accepted"].as_bool().unwrap_or(true))
}

/// A phone that was vouched for and removed while one host was away. Then the
/// hub's files come from a backup of the time before.
#[tokio::test(flavor = "multi_thread")]
async fn a_backup_of_the_hub_brings_nobody_back() {
    let mut fleet = Fleet::new(&["mini", "studio"]).await;
    let lost = paired(&fleet.hub, 7).await;
    fleet.satellites[1].stop("TERM");
    let word = json!({ "device": lost.device, "signature": fleet.phone.vouches(&lost) });
    let (client, token) = (&fleet.phone.client, &fleet.phone.token);
    client.post_as("/v1/endorse", token, &word).await.ok();
    eventually("mini accepts it", || {
        counts(&fleet.satellites[0], &lost) == Some(true)
    })
    .await;
    let state = fleet.hub.host.state();
    let backup = tempfile::tempdir().unwrap();
    copy(&state, backup.path());
    let (said, _) = revoke(&fleet.hub, "iPhone 7");
    assert!(said.contains("NOT CONFIRMED by studio:"), "{said}");

    // Only the list of devices: the hub itself knows better.
    fleet.hub.stop("TERM");
    fs::copy(
        backup.path().join("devices.json"),
        state.join("devices.json"),
    )
    .unwrap();
    fleet.hub.start();
    assert_eq!(counts(&fleet.hub, &lost), None);
    assert_eq!(fleet.hub.status()["left_out"], json!(["iPhone 7"]));
    fleet.satellites[1].start();
    fleet.phone.sign_in().await;
    fleet.connected().await;
    for site in &fleet.satellites {
        assert_eq!(counts(site, &lost), None);
    }

    // All of its files: the hub believes them, and the other hosts do not. One of
    // them had never trusted this phone.
    fleet.hub.stop("TERM");
    fs::remove_file(state.join("removed.json")).unwrap();
    copy(backup.path(), &state);
    fleet.hub.start();
    fleet.phone.sign_in().await;
    fleet.connected().await;
    assert_eq!(
        counts(&fleet.hub, &lost),
        Some(true),
        "as the documents say"
    );
    for site in &fleet.satellites {
        eventually("the host hears of it", || counts(site, &lost).is_some()).await;
        assert_eq!(
            counts(site, &lost),
            Some(false),
            "{}",
            site.status()["name"]
        );
    }
    let _: Value = fleet.phone.state().await;
}
