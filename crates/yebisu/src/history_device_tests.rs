use super::{Manifest, layout_sizes, restore_allowed};
use serde_json::json;

fn manifest() -> serde_json::Value {
    json!({
        "run_id": "run-123", "host": "example", "core_session": "owned-session",
        "fixture_script": "/tmp/fixture.py", "case": "primary",
        "panes": 4, "columns": 200, "emitted_rows": 60000
    })
}

#[test]
fn layout_uses_the_real_emulator_types() {
    let sizes = layout_sizes();
    assert_eq!(sizes.pointer_bits, usize::BITS);
    assert!(sizes.cell_bytes > 0 && sizes.row_bytes > 0);
    assert_eq!(sizes.architecture, std::env::consts::ARCH);
}

#[test]
fn normal_launch_restores_and_history_mode_starts_disconnected() {
    assert!(restore_allowed(false));
    assert!(!restore_allowed(true));
}

#[test]
fn dedicated_writer_persists_the_received_record() -> Result<(), Box<dyn std::error::Error>> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let directory = std::env::temp_dir().join(format!(
        "history-{}-{}",
        std::process::id(),
        stamp.as_nanos()
    ));
    std::fs::create_dir(&directory)?;
    let path = directory.join("history-run.jsonl");
    let observation = crate::observation::Observation::history_at(
        path.clone(),
        "run-1".into(),
        "launch-1".into(),
    );
    assert!(observation.try_record(json!({"kind": "run-start", "sequence": 1})));
    assert!(observation.flush(std::time::Duration::from_secs(3)).is_ok());
    let contents = std::fs::read_to_string(&path)?;
    let record: serde_json::Value = serde_json::from_str(contents.trim())?;
    assert_eq!(record["kind"], "run-start");
    assert_eq!(record["sequence"], 1);
    assert_eq!(record["run_id"], "run-1");
    assert_eq!(record["launch_id"], "launch-1");
    assert_eq!(record["pid"], std::process::id());
    drop(observation);
    std::fs::remove_file(path)?;
    std::fs::remove_dir(directory)?;
    Ok(())
}

#[test]
fn history_writer_does_not_replace_a_prior_run() -> Result<(), Box<dyn std::error::Error>> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let directory = std::env::temp_dir().join(format!(
        "history-existing-{}-{}",
        std::process::id(),
        stamp.as_nanos()
    ));
    std::fs::create_dir(&directory)?;
    let path = directory.join("history-run.jsonl");
    std::fs::write(&path, "previous run\n")?;
    let observation = crate::observation::Observation::history_at(
        path.clone(),
        "run-1".into(),
        "launch-1".into(),
    );
    let queued = observation.try_record(json!({"kind": "run-start"}));
    if queued {
        assert!(
            observation
                .flush(std::time::Duration::from_millis(200))
                .is_err()
        );
    }
    assert_eq!(std::fs::read_to_string(&path)?, "previous run\n");
    drop(observation);
    std::fs::remove_file(path)?;
    std::fs::remove_dir(directory)?;
    Ok(())
}

#[test]
fn accepts_bounded_manifest_and_rejects_unsafe_identifiers_and_geometry() {
    let good = manifest();
    let parsed = Manifest::parse(&good.to_string());
    assert!(parsed.is_ok());
    for (name, value) in [
        ("run_id", json!("../escape")),
        ("fixture_script", json!("relative.py")),
        ("columns", json!(201)),
        ("panes", json!(3)),
        ("emitted_rows", json!(60001)),
        ("emitted_rows", json!(59999)),
        ("case", json!("unknown")),
        ("case_id", json!("../escape")),
        ("columns", json!(120)),
        ("host", json!("bad\nhost")),
    ] {
        let mut invalid = good.clone();
        invalid[name] = value;
        assert!(Manifest::parse(&invalid.to_string()).is_err(), "{name}");
    }
    assert!(Manifest::parse(&"a".repeat(8193)).is_err());
    for (panes, columns) in [(1, 120), (2, 120), (4, 120), (1, 200), (2, 200)] {
        let mut valid = good.clone();
        valid["case"] = json!("matrix");
        valid["panes"] = json!(panes);
        valid["columns"] = json!(columns);
        assert!(Manifest::parse(&valid.to_string()).is_ok());
        valid["case_id"] = json!(format!("matrix-{panes}x{columns}"));
        assert!(Manifest::parse(&valid.to_string()).is_ok());
    }
}

#[test]
fn reconnect_permit_requires_same_fixture_and_explicit_one_time_arm() -> crate::Result<()> {
    use super::{RECONNECT_LIMIT, ReconnectIdentity, ReconnectPermit};
    use std::time::Instant;
    let identity = ReconnectIdentity {
        run_id: "run-1".into(),
        host: "host".into(),
        core_id: "core-1".into(),
        terminals: vec!["t1".into(), "parking".into()],
    };
    let now = Instant::now();
    let mut never_armed = ReconnectPermit::default();
    never_armed.ready(identity.clone())?;
    assert!(never_armed.claim(&identity, now).is_err());
    let mut permit = ReconnectPermit::default();
    assert!(permit.arm(now).is_err());
    permit.ready(identity.clone())?;
    permit.arm(now)?;
    assert!(permit.arm(now).is_err());
    permit.claim(&identity, now + RECONNECT_LIMIT)?;
    assert!(permit.claim(&identity, now).is_err());
    for bad in [
        ReconnectIdentity {
            run_id: "wrong".into(),
            ..identity.clone()
        },
        ReconnectIdentity {
            host: "wrong".into(),
            ..identity.clone()
        },
        ReconnectIdentity {
            core_id: "wrong".into(),
            ..identity.clone()
        },
        ReconnectIdentity {
            terminals: vec!["other".into()],
            ..identity.clone()
        },
    ] {
        let mut p = ReconnectPermit::default();
        p.ready(identity.clone())?;
        p.arm(now)?;
        assert!(p.claim(&bad, now).is_err());
        assert!(p.claim(&identity, now).is_err());
    }
    let mut expired = ReconnectPermit::default();
    expired.ready(identity.clone())?;
    expired.arm(now)?;
    assert!(
        expired
            .claim(
                &identity,
                now + RECONNECT_LIMIT + std::time::Duration::from_nanos(1)
            )
            .is_err()
    );
    let mut background = ReconnectPermit::default();
    background.ready(identity.clone())?;
    background.arm(now)?;
    background.invalidate();
    assert!(background.claim(&identity, now).is_err());
    Ok(())
}
