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
    assert_eq!(Settings::load(&path).headless, (200, 120));
    write(
        path.clone(),
        "headless = \"100 x 30\"\nhistory_mb = 1.0\nnotes = true\n",
    );
    assert_eq!(Settings::load(&path).headless, (100, 30));
    // The core gives up on the whole file for any value of the wrong type.
    let broken = [
        "headless = \"0x30\"",
        "headless = 3",
        "= =",
        "headless = \"100x30\"\nwait_timeout = \"long\"",
    ];
    for broken in broken {
        write(path.clone(), broken);
        assert_eq!(Settings::load(&path).headless, (200, 120), "{broken}");
    }
}

#[test]
fn settings_that_were_taken_away_have_changed_too() {
    let home = folder();
    let path = home.path().join("herdr-core/config.toml");
    let changed = || Settings::load(&path).changed.map_or(0, |at| at.0);
    write(path.clone(), "headless = \"150x50\"\n");
    let at = fs::metadata(&path).map_or(0, |found| found.mtime() as u64);
    assert!(changed() >= at * 1000);
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000);
    // A file that was moved there may be older than the move.
    let file = File::options().write(true).open(&path);
    file.and_then(|file| file.set_modified(old))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(changed() >= at * 1000);
    fs::remove_file(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(changed() >= at * 1000);
    fs::remove_dir(home.path().join("herdr-core")).unwrap_or_else(|e| panic!("{e}"));
    assert!(changed() >= at * 1000);
}

#[test]
fn a_core_that_takes_no_connection_is_not_waited_for() {
    use std::{os::fd::OwnedFd, sync::mpsc, time::Duration};
    let home = folder();
    let socket = home.path().join("full.sock");
    let fail = |e: rustix::io::Errno| -> OwnedFd { panic!("{e}") };
    let listener = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None);
    let listener = listener.unwrap_or_else(fail);
    let address = SocketAddrUnix::new(&socket).unwrap_or_else(|e| panic!("{e}"));
    rustix::net::bind(&listener, &address).unwrap_or_else(|e| panic!("{e}"));
    // 0 would mean as many as the system allows on macOS.
    rustix::net::listen(&listener, 1).unwrap_or_else(|e| panic!("{e}"));
    let session = Session {
        name: "full".to_owned(),
        state: home.path().to_owned(),
        socket,
    };
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || {
        let held: Vec<_> = (0..10).map(|_| connect(&session)).collect();
        let _ = done.send(held.iter().filter(|one| one.is_some()).count());
    });
    let connected = wait.recv_timeout(Duration::from_secs(5));
    assert!(connected.is_ok_and(|count| count < 10));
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

#[test]
fn every_host_says_when_it_started() {
    let mac = "{ sec = 1767225600, usec = 120000 } Thu Jan  1 00:00:00 2026\n";
    assert_eq!(started(mac, "{ sec = "), Some(Moment(1_767_225_600_000)));
    let linux = "cpu 1 2\nbtime 1767225600\nprocesses 7\n";
    assert_eq!(started(linux, "btime "), Some(Moment(1_767_225_600_000)));
    for broken in ["", "btime", "btime x", "btime 99999999999999999999999"] {
        assert_eq!(started(broken, "btime "), None);
    }
    let now = crate::control::now();
    let booted = booted().unwrap_or_else(|| panic!("this host does not say when it started"));
    assert!(
        booted <= now && now.since(booted) < 10 * 365 * 86_400_000,
        "{booted:?}"
    );
}
