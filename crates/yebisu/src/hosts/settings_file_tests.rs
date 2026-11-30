use super::*;
use crate::hosts::settings_file_race_tests::save_fixture;

fn store(name: &str) -> Store {
    let root = std::env::temp_dir().join(format!(
        "yebisu-settings-file-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    Store { root }
}

fn file(path: &str, approved: bool) -> SettingsFile {
    SettingsFile {
        path: path.to_owned(),
        reader_approved: approved,
    }
}

#[test]
fn nothing_is_recorded_until_the_owner_enters_a_path() -> Result<()> {
    let store = store("none");
    assert_eq!(store.settings_file("u@h:22")?, None);
    Ok(())
}

#[test]
fn a_recorded_path_and_approval_round_trip_per_host() -> Result<()> {
    let store = store("round");
    store.save("a@h:22")?;
    store.save("b@h:22")?;
    save_fixture(
        &store,
        "a@h:22",
        &file("/home/a/.config/herdr/config.toml", true),
    )?;
    save_fixture(&store, "b@h:22", &file("/home/b/config.toml", false))?;
    assert_eq!(
        store.settings_file("a@h:22")?,
        Some(file("/home/a/.config/herdr/config.toml", true))
    );
    assert_eq!(
        store.settings_file("b@h:22")?,
        Some(file("/home/b/config.toml", false))
    );
    store.delete("a@h:22", None)?;
    assert_eq!(store.settings_file("a@h:22")?, None);
    assert!(store.settings_file("b@h:22")?.is_some());
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn a_path_the_reader_would_refuse_is_never_stored() -> Result<()> {
    let store = store("refuse");
    store.save("a@h:22")?;
    let (token, _) = store.load_settings_file("a@h:22")?;
    for path in ["", "relative", "/a/../b", "/a//b", "/a/b\n", "/"] {
        assert!(matches!(
            store.set_settings_file(&token, &file(path, true)),
            Err(Error::SettingsFilePath)
        ));
    }
    assert!(!store.root.join(FILE).exists());
    Ok(())
}

#[test]
fn an_oversize_or_foreign_version_file_is_an_error_not_a_default() -> Result<()> {
    let store = store("bad");
    fs::create_dir_all(&store.root)?;
    fs::write(store.root.join(FILE), r#"{"version":2,"files":{}}"#)?;
    assert!(store.settings_file("a@h:22").is_err());
    fs::write(
        store.root.join(FILE),
        r#"{"version":1,"files":{"a@h:22":{"path":"relative","reader":null}}}"#,
    )?;
    assert!(store.settings_file("a@h:22").is_err());
    fs::write(store.root.join(FILE), vec![b' '; 70_000])?;
    assert!(store.settings_file("a@h:22").is_err());
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn path_length_boundaries_and_foreign_profile() -> Result<()> {
    let store = store("boundary");
    store.save("a@h:22")?;
    let (token, _) = store.load_settings_file("a@h:22")?;
    let valid = format!("/{}", "a".repeat(4095));
    save_fixture(&store, "a@h:22", &file(&valid, true))?;
    assert_eq!(
        store.load_settings_file("a@h:22")?.1,
        Some(file(&valid, true))
    );
    let invalid = format!("{valid}a");
    assert!(matches!(
        store.set_settings_file(&token, &file(&invalid, true)),
        Err(Error::SettingsFilePath)
    ));
    fs::write(
        store.root.join(FILE),
        r#"{"version":1,"files":{"a@h:22":{"path":"/tmp/settings","reader":"future"}}}"#,
    )?;
    assert_eq!(
        store.load_settings_file("a@h:22")?.1,
        Some(file("/tmp/settings", false))
    );
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn oversized_serialization_does_not_create_a_pending_file() -> Result<()> {
    let store = store("capacity");
    for index in 0..17 {
        store.save(&format!("a{index}@h:22"))?;
    }
    let path = format!("/{}", "a".repeat(4095));
    for index in 0..16 {
        let write = save_fixture(&store, &format!("a{index}@h:22"), &file(&path, true));
        if let Err(error) = write {
            assert!(
                matches!(error, Error::Storage(ref source) if source.kind() == std::io::ErrorKind::InvalidData)
            );
            assert!(
                !store
                    .root
                    .join("yebisu-host-settings-files.pending")
                    .exists()
            );
            assert!(
                store
                    .load_settings_file(&format!("a{index}@h:22"))?
                    .1
                    .is_none()
            );
            fs::remove_dir_all(&store.root)?;
            return Ok(());
        }
    }
    Err(std::io::Error::other("capacity limit was not reached").into())
}
