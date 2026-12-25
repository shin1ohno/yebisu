use super::*;
use std::fs;

const STARTED: Moment = Moment(2_000_000_000_000);

/// A core of this version with the settings in `folder`.
fn core(folder: &tempfile::TempDir, version: &str, features: &[&str]) -> Core {
    let (ours, _) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
    let hello = wire::Hello {
        generation: 1,
        version: version.to_owned(),
        core: wire::Identity {
            id: "core".to_owned(),
        },
        framed: true,
        features: features.iter().map(|&name| name.to_owned()).collect(),
    };
    let session = Session {
        name: "test".to_owned(),
        state: folder.path().to_owned(),
        socket: folder.path().join("none"),
    };
    let link = Link::new(1, ours).unwrap_or_else(|e| panic!("{e}"));
    // No process has the number 0, so the file given here counts.
    let status = wire::ServerStatus {
        pid: 0,
        uptime_ms: 0,
    };
    let config = folder.path().join("config.toml");
    Core::new(hello, session, link, config, status, STARTED)
}

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"))
}

/// Whether the reader sits down at a terminal of 100x30 made at `created`.
fn welcome(core: &Core, created: u64) -> bool {
    core.welcomes(&wire::Terminal {
        cols: 100,
        rows: 30,
        created_ms: created,
        ..wire::Terminal::default()
    })
}

#[test]
fn nobody_sits_down_where_leaving_would_resize() {
    let folder = folder();
    let core = core(&folder, "0.1.13", &["attach"]);
    assert!(core.may_watch((200, 120), None));
    // It is older than the core: whoever gave it this size may be gone.
    assert!(!core.may_watch((100, 30), None));
    assert!(!welcome(&core, STARTED.0 - 60_000));
    // Too close to the start to tell.
    assert!(!welcome(&core, STARTED.0 + 500));
    // Made since the core started: somebody leads it.
    assert!(welcome(&core, STARTED.0 + 60_000));
    // The core sized it just now.
    assert!(core.may_watch((100, 30), Some(Moment(STARTED.0 + 1))));
}

#[test]
fn a_size_from_before_the_settings_changed_is_unexplained() {
    let folder = folder();
    let core = core(&folder, "0.1.13", &["attach"]);
    let write = |text| fs::write(folder.path().join("config.toml"), text);
    write("headless = \"150x50\"").unwrap_or_else(|e| panic!("{e}"));
    assert!(core.may_watch((150, 50), None) && !core.may_watch((200, 120), None));
    // The file is from now, which is long before this core of the future.
    assert!(core.may_watch((200, 120), Some(STARTED)));
    assert!(!core.may_watch((200, 120), Some(Moment(1_000_000))));
}

#[test]
fn newer_cores_let_only_typing_viewers_claim_the_size() {
    let folder = folder();
    let before = STARTED.0 - 60_000;
    assert!(welcome(&core(&folder, "0.1.23", &[]), before));
    assert!(welcome(&core(&folder, "?", &["size_control"]), before));
    // Of those in between nothing is known, except what they do themselves.
    for version in ["0.1.18", "nightly"] {
        let core = core(&folder, version, &[]);
        assert!(!welcome(&core, before), "{version}");
        assert!(!welcome(&core, STARTED.0 + 60_000), "{version}");
        assert!(core.may_watch((100, 30), Some(STARTED)), "{version}");
    }
}
