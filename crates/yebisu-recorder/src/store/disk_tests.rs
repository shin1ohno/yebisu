use super::*;
use crate::store::support::{Bench, ok};
use std::os::unix::fs::symlink;

fn mode(path: &Path) -> u32 {
    ok(fs::metadata(path)).mode() & 0o777
}

#[test]
fn a_folder_is_for_its_owner_alone() {
    let folder = ok(tempfile::tempdir());
    let own = folder.path().join("a/b");
    ok(own_folder(&own));
    assert_eq!(mode(&own), 0o700);
    ok(fs::set_permissions(&own, fs::Permissions::from_mode(0o755)));
    ok(own_folder(&own));
    assert_eq!(mode(&own), 0o700);
}

#[test]
fn a_link_is_no_place_for_recordings() {
    let folder = ok(tempfile::tempdir());
    let (real, link) = (folder.path().join("real"), folder.path().join("link"));
    ok(fs::create_dir(&real));
    ok(symlink(&real, &link));
    assert!(own_folder(&link).is_err());
    let loose = folder.path().join("loose");
    ok(symlink(folder.path().join("nowhere"), &loose));
    assert!(own_folder(&loose).is_err());
    let file = folder.path().join("file");
    ok(fs::write(&file, ""));
    assert!(own_folder(&file).is_err());
}

#[test]
fn a_file_is_replaced_whole_or_not_at_all() {
    let bench = Bench::new();
    let path = bench.path().join("file");
    ok(replace(&*bench.disk, &path, b"old"));
    bench.disk.fill(2);
    assert!(replace(&*bench.disk, &path, b"new one").is_err());
    assert_eq!(ok(fs::read(&path)), b"old");
    assert!(!unfinished(&path).exists());
    bench.disk.free();
    ok(replace(&*bench.disk, &path, b"new one"));
    assert_eq!(ok(fs::read(&path)), b"new one");
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn a_file_that_is_too_long_is_not_read() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("file");
    assert_eq!(ok(read(&path, 3)), None);
    ok(fs::write(&path, "abc"));
    assert_eq!(ok(read(&path, 3)).as_deref(), Some(&b"abc"[..]));
    ok(fs::write(&path, "abcd"));
    assert!(read(&path, 3).is_err());
}
