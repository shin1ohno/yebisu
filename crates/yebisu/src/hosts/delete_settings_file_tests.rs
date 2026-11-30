use super::{SettingsFile, Store, settings_file_race_tests::save_fixture};
use crate::Result;
use std::fs;

fn fixture(name: &str) -> Store {
    let root = std::env::temp_dir().join(format!(
        "yebisu-delete-consent-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    Store { root }
}

#[test]
fn forget_failure_keeps_host_listed() -> Result<()> {
    let store = fixture("failure");
    store.save("a@h:22")?;
    fs::write(store.root.join("yebisu-host-settings-files.json"), b"bad")?;
    assert!(store.delete("a@h:22", None).is_err());
    assert!(store.load_hosts()?.targets.contains(&"a@h:22".to_owned()));
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn readding_an_orphan_target_starts_unapproved() -> Result<()> {
    let store = fixture("orphan");
    store.save("a@h:22")?;
    save_fixture(
        &store,
        "a@h:22",
        &SettingsFile {
            path: "/tmp/config".into(),
            reader_approved: true,
        },
    )?;
    fs::remove_file(store.root.join("yebisu-hosts.json"))?;
    store.save("a@h:22")?;
    assert_eq!(store.load_settings_file("a@h:22")?.1, None);
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn stale_token_cannot_restore_deleted_target() -> Result<()> {
    let store = fixture("incarnation");
    store.save("a@h:22")?;
    let (token, _) = store.load_settings_file("a@h:22")?;
    store.delete("a@h:22", None)?;
    store.save("a@h:22")?;
    assert!(
        store
            .set_settings_file(
                &token,
                &SettingsFile {
                    path: "/tmp/config".into(),
                    reader_approved: true
                }
            )
            .is_err()
    );
    assert_eq!(store.load_settings_file("a@h:22")?.1, None);
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn approval_is_durable_before_hosts_removal() -> Result<()> {
    let store = fixture("order");
    store.save("a@h:22")?;
    save_fixture(
        &store,
        "a@h:22",
        &SettingsFile {
            path: "/tmp/config".into(),
            reader_approved: true,
        },
    )?;
    fs::create_dir(store.root.join("yebisu-target.pending"))?;
    assert!(store.delete("a@h:22", None).is_err());
    let fresh = Store {
        root: store.root.clone(),
    };
    assert!(fresh.load_hosts()?.targets.contains(&"a@h:22".to_owned()));
    assert_eq!(fresh.load_settings_file("a@h:22")?.1, None);
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn new_target_is_not_added_if_orphan_cleanup_fails() -> Result<()> {
    let store = fixture("add-failure");
    fs::create_dir_all(&store.root)?;
    fs::write(store.root.join("yebisu-host-settings-files.json"), b"bad")?;
    assert!(store.save("a@h:22").is_err());
    assert!(!store.load_hosts()?.targets.contains(&"a@h:22".to_owned()));
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn existing_target_save_keeps_consent() -> Result<()> {
    let store = fixture("existing");
    store.save("a@h:22")?;
    let file = SettingsFile {
        path: "/tmp/config".into(),
        reader_approved: true,
    };
    save_fixture(&store, "a@h:22", &file)?;
    store.save("a@h:22")?;
    assert_eq!(store.load_settings_file("a@h:22")?.1, Some(file));
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn orphan_cleanup_survives_process_restart() -> Result<()> {
    const CHILD_ROOT: &str = "YEBISU_CONSENT_CHILD_ROOT";
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        let store = Store { root: root.into() };
        store.save("a@h:22")?;
        assert_eq!(store.load_settings_file("a@h:22")?.1, None);
        return Ok(());
    }
    let store = fixture("restart");
    store.save("a@h:22")?;
    save_fixture(
        &store,
        "a@h:22",
        &SettingsFile {
            path: "/tmp/config".into(),
            reader_approved: true,
        },
    )?;
    fs::remove_file(store.root.join("yebisu-hosts.json"))?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .arg("--exact")
        .arg("hosts::delete_settings_file_tests::orphan_cleanup_survives_process_restart")
        .env(CHILD_ROOT, &store.root)
        .status()?;
    assert!(status.success());
    assert_eq!(store.load_settings_file("a@h:22")?.1, None);
    fs::remove_dir_all(&store.root)?;
    Ok(())
}
