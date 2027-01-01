use super::*;
use crate::store::support::ok;
use std::{fs, os::unix::fs::symlink};

#[test]
fn setting_up_twice_keeps_the_keys() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("root");
    assert!(Root::open(&path).is_err());
    let first = ok(Root::create(&path));
    let files = || ["key", "mask.key", "host.json"].map(|name| ok(fs::read(path.join(name))));
    let before = files();
    let second = ok(Root::create(&path));
    assert_eq!(files(), before);
    assert_eq!(first.host(), second.host());
    assert_eq!(first.key().expose(), second.key().expose());
    assert_eq!(first.mask_key().len(), 44);
    assert_ne!(before[0], before[1]);
}

#[test]
fn a_root_that_is_a_link_is_refused() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("root");
    ok(Root::create(&path));
    let link = folder.path().join("link");
    ok(symlink(&path, &link));
    assert!(Root::open(&link).is_err());
    assert!(Root::create(&link).is_err());
}

#[test]
fn a_missing_mask_key_leaves_nothing_to_mask_with() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("root");
    ok(Root::create(&path));
    ok(fs::remove_file(path.join("mask.key")));
    let root = ok(Root::open(&path));
    assert!(crate::mask::Rules::load(root.mask_key()).is_err());
}

#[test]
fn one_process_writes_at_a_time() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("root");
    let root = ok(Root::create(&path));
    let lock = ok(root.lock());
    assert!(lock.is_some());
    // Another opening of the same file is as good as another process.
    let other = ok(Root::open(&path));
    assert!(ok(other.lock()).is_none() && other.is_locked());
    drop(lock);
    assert!(ok(other.lock()).is_some());
}

#[test]
fn another_layout_is_not_touched() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("root");
    let host = ok(Root::create(&path)).host();
    ok(fs::write(
        path.join("host.json"),
        format!("{{\"host\":\"{host}\",\"version\":2}}"),
    ));
    assert!(Root::open(&path).is_err());
}
