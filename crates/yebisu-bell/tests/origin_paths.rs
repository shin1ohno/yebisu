#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The state directory: who may enter it, and what a file in it can be.

mod origin_support;

use origin_support::Temp;
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    os::unix::fs::{PermissionsExt as _, chown, symlink},
    path::{Path, PathBuf},
    process::Command,
};
use yebisu_bell::{
    Error,
    paths::{StateDir, locate_with},
};

fn locate(variables: &[(&str, &str)]) -> Option<PathBuf> {
    let variables: HashMap<&str, OsString> = variables
        .iter()
        .map(|(name, value)| (*name, OsString::from(value)))
        .collect();
    locate_with(|name| variables.get(name).cloned()).ok()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn finds_the_directory_in_the_documented_order() {
    let all = [
        ("YEBISU_BELL_STATE", "/srv/bell"),
        ("XDG_STATE_HOME", "/state"),
        ("HOME", "/home/me"),
    ];
    assert_eq!(locate(&all), Some("/srv/bell".into()));
    assert_eq!(locate(&all[1..]), Some("/state/yebisu-bell".into()));
    assert_eq!(
        locate(&all[2..]),
        Some("/home/me/.local/state/yebisu-bell".into())
    );
    assert_eq!(locate(&[]), None);
}

#[test]
fn ignores_empty_and_relative_places() {
    let home = ("HOME", "/home/me");
    let fallback = Some("/home/me/.local/state/yebisu-bell".into());
    assert_eq!(locate(&[("XDG_STATE_HOME", "state"), home]), fallback);
    assert_eq!(locate(&[("XDG_STATE_HOME", ""), home]), fallback);
    assert_eq!(locate(&[("YEBISU_BELL_STATE", ""), home]), fallback);
    // The program's own variable is a decision: a mistake in it must be heard.
    assert_eq!(locate(&[("YEBISU_BELL_STATE", "bell"), home]), None);
    assert_eq!(locate(&[("HOME", "me")]), None);
}

#[test]
fn creates_a_private_directory_and_opens_it_again() {
    let temp = Temp::new();
    let path = temp.path().join("a/b");
    let state = StateDir::open(&path).unwrap();
    assert_eq!(mode(&path), 0o700);
    assert_eq!(StateDir::open(&path).unwrap(), state);
    let inner = state.directory("tls").unwrap();
    assert_eq!(inner.path(), path.join("tls"));
    assert_eq!(mode(inner.path()), 0o700);
}

#[test]
fn refuses_a_directory_others_may_enter() {
    let temp = Temp::new();
    for open in [0o750, 0o701, 0o770, 0o777, 0o704] {
        temp.state();
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(open)).unwrap();
        let error = StateDir::open(temp.path()).unwrap_err().to_string();
        assert!(error.contains("chmod 700"), "{error}");
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[test]
fn refuses_a_directory_of_another_user() {
    if !rustix::process::geteuid().is_root() {
        return; // Only root can give a directory away.
    }
    let temp = Temp::new();
    temp.state();
    chown(temp.path(), Some(65_534), None).unwrap();
    let error = StateDir::open(temp.path()).unwrap_err().to_string();
    assert!(error.contains("another user"), "{error}");
}

#[test]
fn refuses_a_link_and_a_file_in_its_place() {
    let temp = Temp::new();
    let real = temp.state().directory("real").unwrap();
    let link = temp.path().join("link");
    symlink(real.path(), &link).unwrap();
    assert!(StateDir::open(&link).is_err());
    fs::write(temp.path().join("file"), "").unwrap();
    assert!(StateDir::open(temp.path().join("file")).is_err());
}

#[test]
fn replaces_files_whole_and_leaves_no_drafts() {
    let temp = Temp::new();
    let state = temp.state();
    assert_eq!(state.read("devices.json", 10).unwrap(), None);
    for content in [&b"one"[..], b"", b"three"] {
        state.write_private("devices.json", content).unwrap();
        assert_eq!(state.read("devices.json", 10).unwrap().unwrap(), content);
        assert_eq!(mode(&temp.path().join("devices.json")), 0o600);
    }
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn creates_a_file_only_once() {
    let temp = Temp::new();
    let state = temp.state();
    assert!(state.create_private("identity.key", b"first").unwrap());
    assert!(!state.create_private("identity.key", b"second").unwrap());
    assert_eq!(state.read("identity.key", 10).unwrap().unwrap(), b"first");
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn reads_up_to_the_limit_and_not_one_byte_more() {
    let temp = Temp::new();
    let state = temp.state();
    state.write_private("config.toml", b"12345").unwrap();
    assert_eq!(state.read("config.toml", 5).unwrap().unwrap(), b"12345");
    let error = state.read("config.toml", 4).unwrap_err().to_string();
    assert!(error.contains("larger than allowed"), "{error}");
    assert!(error.contains("config.toml") && !error.contains("12345"));
}

#[test]
fn follows_no_link_and_waits_for_no_pipe() {
    let temp = Temp::new();
    let state = temp.state();
    state.write_private("real", b"secret").unwrap();
    symlink(temp.path().join("real"), temp.path().join("link")).unwrap();
    assert!(state.read("link", 100).is_err());
    state.directory("folder").unwrap();
    assert!(state.read("folder", 100).is_err());
    let pipe = temp.path().join("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    assert!(state.read("pipe", 100).is_err());
}

#[test]
fn no_name_leads_out_of_the_directory() {
    let temp = Temp::new();
    let state = temp.state();
    for name in ["", ".", "..", "../x", "a/b", "/etc/passwd", "a\0b"] {
        assert!(
            matches!(state.read(name, 1), Err(Error::NotFound(_))),
            "{name:?}"
        );
        assert!(state.write_private(name, b"").is_err(), "{name:?}");
        assert!(state.directory(name).is_err(), "{name:?}");
    }
}
