use super::{Manifest, layout_sizes, restore_allowed};
use serde_json::json;

fn manifest() -> serde_json::Value {
    json!({
        "run_id": "run-123", "host": "example", "core_session": "owned-session",
        "fixture_script": "/tmp/fixture.py", "case": "primary",
        "panes": 4, "columns": 200, "emitted_rows": 60000, "fixture_timeout": 7860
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
fn qa_session_seed_is_in_memory_and_normal_launch_is_unchanged() -> crate::Result<()> {
    let mut state = crate::shell::herdr2_frame::Herdr2State::default();
    super::seed_selected_session(&mut state, None);
    assert_eq!(state.selected_session("example"), "default");
    let manifest = Manifest::parse(&manifest().to_string())?;
    super::seed_selected_session(&mut state, Some(&manifest));
    assert_eq!(state.selected_session("example"), "owned-session");
    assert_eq!(state.selected_session("other"), "default");
    Ok(())
}

#[test]
fn connect_request_is_recorded_only_for_qa() -> Result<(), Box<dyn std::error::Error>> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let directory = std::env::temp_dir().join(format!(
        "history-connect-{}-{}",
        std::process::id(),
        stamp.as_nanos()
    ));
    std::fs::create_dir(&directory)?;
    let path = directory.join("history.jsonl");
    super::record_connect_request(None, "example", "owned-session")?;
    assert!(!path.exists());
    let observation = crate::observation::Observation::history_at(
        path.clone(),
        "run-123".into(),
        "launch-1".into(),
    );
    let qa = super::HistoryQa {
        manifest: Manifest::parse(&manifest().to_string())?,
        observation,
        launch_id: "launch-1".into(),
    };
    super::record_connect_request(Some(&qa), "example", "owned-session")?;
    assert!(
        qa.observation
            .flush(std::time::Duration::from_secs(3))
            .is_ok()
    );
    let value: serde_json::Value = serde_json::from_str(std::fs::read_to_string(&path)?.trim())?;
    assert_eq!(value["kind"], "qa-connect-request");
    assert_eq!(value["host"], "example");
    assert_eq!(value["core_session"], "owned-session");
    assert!(value["time"].as_f64().is_some());
    drop(qa);
    std::fs::remove_file(path)?;
    std::fs::remove_dir(directory)?;
    Ok(())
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
        ("fixture_timeout", json!(660)),
        ("fixture_timeout", json!(14401)),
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

#[test]
fn reconnect_slot_preserves_one_matching_fixture_and_expires_safely() -> crate::Result<()> {
    use super::{
        RECONNECT_LIMIT, ReconnectIdentity, arm_reconnect, expire_reconnect, invalidate_reconnect,
        invalidate_unarmed_reconnect, reconnect_identity, retain_reconnect, take_reconnect,
    };
    use std::time::Instant;
    let identity = ReconnectIdentity {
        run_id: "slot-run".into(),
        host: "host".into(),
        core_id: "core".into(),
        terminals: vec!["t1".into(), "parking".into()],
    };
    assert!(!arm_reconnect("no-manifest")?);
    invalidate_reconnect("slot-background-before-gate");
    assert!(
        retain_reconnect(
            "slot-background-before-gate",
            identity.clone(),
            Box::new(1_u32)
        )
        .is_err()
    );
    assert!(reconnect_identity("slot-background-before-gate").is_err());
    retain_reconnect("slot-normal", identity.clone(), Box::new(42_u32))?;
    invalidate_unarmed_reconnect("slot-normal");
    assert!(take_reconnect("slot-normal", &identity).is_err());
    retain_reconnect("slot-good", identity.clone(), Box::new(42_u32))?;
    assert_eq!(reconnect_identity("slot-good")?, Some(identity.clone()));
    assert!(arm_reconnect("slot-good")?);
    let value = take_reconnect("slot-good", &identity)?
        .ok_or(crate::Error::HistoryObservation("test fixture missing"))?;
    let value = value
        .downcast::<u32>()
        .map_err(|_| crate::Error::HistoryObservation("test fixture type"))?;
    assert_eq!(*value, 42);
    assert!(take_reconnect("slot-good", &identity).is_err());
    retain_reconnect("slot-wrong", identity.clone(), Box::new(42_u32))?;
    assert!(arm_reconnect("slot-wrong")?);
    let wrong = ReconnectIdentity {
        core_id: "different".into(),
        ..identity.clone()
    };
    assert!(take_reconnect("slot-wrong", &wrong).is_err());
    assert!(take_reconnect("slot-wrong", &identity).is_err());
    struct DropSignal(std::sync::mpsc::Sender<()>);
    impl Drop for DropSignal {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (dropped, observed) = std::sync::mpsc::channel();
    retain_reconnect(
        "slot-expired",
        identity.clone(),
        Box::new(DropSignal(dropped)),
    )?;
    assert!(arm_reconnect("slot-expired")?);
    expire_reconnect("slot-expired", Instant::now() + RECONNECT_LIMIT);
    assert!(
        observed
            .recv_timeout(std::time::Duration::from_secs(1))
            .is_ok()
    );
    assert!(take_reconnect("slot-expired", &identity).is_err());
    retain_reconnect("slot-wrong-run", identity.clone(), Box::new(42_u32))?;
    assert!(arm_reconnect("slot-wrong-run")?);
    let wrong_run = ReconnectIdentity {
        run_id: "other".into(),
        ..identity.clone()
    };
    assert!(take_reconnect("slot-wrong-run", &wrong_run).is_err());
    retain_reconnect("slot-background", identity.clone(), Box::new(42_u32))?;
    assert!(arm_reconnect("slot-background")?);
    invalidate_reconnect("slot-background");
    assert!(take_reconnect("slot-background", &identity).is_err());
    Ok(())
}
