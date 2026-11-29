use super::*;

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
    store.set_settings_file("a@h:22", &file("/home/a/.config/herdr/config.toml", true))?;
    store.set_settings_file("b@h:22", &file("/home/b/config.toml", false))?;
    assert_eq!(
        store.settings_file("a@h:22")?,
        Some(file("/home/a/.config/herdr/config.toml", true))
    );
    assert_eq!(
        store.settings_file("b@h:22")?,
        Some(file("/home/b/config.toml", false))
    );
    store.forget_settings_file("a@h:22")?;
    assert_eq!(store.settings_file("a@h:22")?, None);
    assert!(store.settings_file("b@h:22")?.is_some());
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn a_path_the_reader_would_refuse_is_never_stored() {
    let store = store("refuse");
    for path in ["", "relative", "/a/../b", "/a//b", "/a/b\n", "/"] {
        assert!(
            store
                .set_settings_file("a@h:22", &file(path, true))
                .is_err()
        );
    }
    assert!(!store.root.join(FILE).exists());
}

#[test]
fn an_oversize_or_foreign_version_file_is_an_error_not_a_default() -> Result<()> {
    let store = store("bad");
    fs::create_dir_all(&store.root)?;
    fs::write(store.root.join(FILE), r#"{"version":2,"files":{}}"#)?;
    assert!(store.settings_file("a@h:22").is_err());
    fs::write(store.root.join(FILE), vec![b' '; 70_000])?;
    assert!(store.settings_file("a@h:22").is_err());
    fs::remove_dir_all(&store.root)?;
    Ok(())
}
