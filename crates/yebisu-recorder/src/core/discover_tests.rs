use super::*;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"))
}

fn write(path: PathBuf, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap_or_else(|e| panic!("{e}"));
    }
    fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_session_is_a_lock_file_with_a_socket_that_is_not_a_holders() {
    let home = folder();
    let lock = |name: &str| home.path().join("herdr-core").join(name).join("core.lock");
    write(lock("night"), "/run/user/1/herdr-core/night.sock");
    write(lock("default"), "/somewhere/else.sock");
    write(
        lock("evil"),
        "/run/user/1/herdr-core/night.holder.0a1b2c3d.sock",
    );
    write(lock("relative"), "night.sock");
    write(lock("huge"), &"/x".repeat(5000));
    write(home.path().join("herdr-core/empty/core.json"), "{}");
    let found = sessions(home.path());
    let names: Vec<_> = found.iter().map(|session| session.name.as_str()).collect();
    assert_eq!(names, ["default", "night"]);
    assert_eq!(
        found[1].socket,
        Path::new("/run/user/1/herdr-core/night.sock")
    );
    assert!(connect(&found[1]).is_none());
    assert!(sessions(Path::new("/does/not/exist")).is_empty());
}

#[test]
fn settings_are_read_as_the_core_reads_them() {
    let home = folder();
    let path = home.path().join("config.toml");
    assert_eq!(Settings::load(&path), Settings::default());
    write(
        path.clone(),
        "headless = \"100 x 30\"\nhistory_mb = 1.0\nnotes = true\n",
    );
    let settings = Settings::load(&path);
    assert_eq!(settings.headless, (100, 30));
    assert!(settings.changed.is_some());
    assert!(settings.history_bytes < 1_048_577.0);
    for broken in ["headless = \"0x30\"", "headless = 3", "= ="] {
        write(path.clone(), broken);
        assert_eq!(Settings::load(&path).headless, (200, 120), "{broken}");
    }
}

#[test]
fn sure_rows_stay_below_what_a_core_was_seen_to_keep() {
    let settings = Settings::default();
    for (cols, kept) in [
        (40, 14231),
        (80, 7353),
        (100, 5663),
        (200, 2866),
        (400, 1371),
    ] {
        let sure = settings.sure_rows(cols);
        assert!(sure < kept * 9 / 10 && sure > kept / 2, "{cols}: {sure}");
    }
}

#[test]
fn the_registry_counts_one_terminal_not_another_with_its_address() {
    let home = folder();
    let look = |address, created| {
        counted(home.path(), address, Moment(created)).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(look("t1", 5), None);
    write(
        home.path().join("terminals.json"),
        r#"{"next_id":4,"holder":null,"terminals":{
            "1":{"address":"t1","created_ms":5,"state":"finished","pid":null,"printed":300000,"extra":[]},
            "2":{"address":"t2","created_ms":6,"state":"live","pid":77},
            "3":{"address":"t3","created_ms":7,"state":"live","pid":null,"reason":"signaled","printed":2}}}"#,
    );
    let found = |printed, running| Some(Counted { printed, running });
    assert_eq!(look("t1", 5), found(300_000, false));
    assert_eq!(look("t1", 9), None);
    assert_eq!(look("t2", 6), found(0, true));
    assert_eq!(look("t3", 7), found(2, false));
    write(home.path().join("terminals.json"), "{");
    assert!(counted(home.path(), "t1", Moment(5)).is_err());
}
