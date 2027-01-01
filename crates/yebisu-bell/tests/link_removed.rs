//! Removed devices, with real programs: on disks that fail, over restarts, and
//! at linked hosts.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use http_support::eventually;
use link_support::{Fleet, Site};
use std::{fs, path::PathBuf};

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
    assert_eq!(fleet.hub.host.json("devices").0, serde_json::json!([]));
    let (status, well) = fleet.hub.host.json("status");
    assert!(!well);
    assert_eq!(status["unfinished"][0]["name"], "iPhone 1");
    assert_eq!(status["unfinished"][0]["lasts"], true);

    fleet.hub.stop("KILL");
    blocked.free();
    fleet.hub.start();
    assert_eq!(fleet.hub.host.json("devices").0, serde_json::json!([]));
    let (status, _) = fleet.hub.host.json("status");
    assert_eq!(status["left_out"], serde_json::json!(["iPhone 1"]));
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
