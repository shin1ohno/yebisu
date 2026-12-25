//! #2093: a mod that ended yebisu while it loaded does not do so again at
//! every launch.
use super::*;
use crate::mod_view::Fixture;
use std::path::Path;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let name = format!("yebisu-load-guard-{name}-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::remove_dir_all(&root).ok();
        Self(root)
    }

    fn files(&self) -> usize {
        fs::read_dir(&self.0).map_or(0, Iterator::count)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn guard(root: &Path, name: &str, launch: &str) -> LoadGuard {
    LoadGuard::new(root.into(), name).in_launch(launch)
}

fn publish(fixture: Fixture, rev: u64) -> wire::Publish {
    fixture.publish(rev).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn issue_2093_a_mod_that_ended_the_last_launch_is_skipped_until_it_changes() -> Result<()> {
    let root = Root::new("skip");
    // The first launch ends while it draws 'files'.
    guard(&root.0, "files", "one").begin(&publish(Fixture::Counter, 1), false)?;
    let files = guard(&root.0, "files", "two");
    // The same content is the same in another publication.
    let again = files.begin(&publish(Fixture::Counter, 7), false);
    assert_eq!(again, Err(Error::Skipped("files".into())));
    assert!(format!("{}", Error::Skipped("files".into())).starts_with("files "));
    let clock = guard(&root.0, "clock", "two");
    clock.begin(&publish(Fixture::Counter, 1), false)?;
    clock.end();
    files.begin(&publish(Fixture::Status, 8), false)?;
    files.end();
    assert_eq!(root.files(), 0);
    guard(&root.0, "files", "three").begin(&publish(Fixture::Counter, 1), false)
}

#[test]
fn issue_2093_a_mod_that_ends_every_launch_waits_for_the_person() -> Result<()> {
    let root = Root::new("again");
    let contents = [Fixture::Counter, Fixture::Status, Fixture::Form];
    for (launch, fixture) in contents.into_iter().enumerate() {
        guard(&root.0, "files", &launch.to_string()).begin(&publish(fixture, 1), false)?;
    }
    let files = guard(&root.0, "files", "four");
    let skipped = files.begin(&publish(Fixture::List, 1), false);
    assert_eq!(skipped, Err(Error::Skipped("files".into())));
    files.begin(&publish(Fixture::List, 1), true)
}

#[test]
fn issue_2093_a_marker_of_this_launch_or_a_broken_one_skips_nothing() -> Result<()> {
    let root = Root::new("own");
    let files = guard(&root.0, "../../files", "one");
    files.begin(&publish(Fixture::Counter, 1), false)?;
    files.begin(&publish(Fixture::Counter, 1), false)?;
    assert_eq!(root.files(), 1, "the name of the mod became a path");
    fs::write(&files.path, b"{").map_err(|e| Error::Marker(e.to_string()))?;
    guard(&root.0, "../../files", "two").begin(&publish(Fixture::Counter, 1), false)
}

#[test]
fn a_marker_with_an_absurd_count_only_waits_for_the_person() -> Result<()> {
    let root = Root::new("count");
    let files = guard(&root.0, "files", "one");
    files.begin(&publish(Fixture::Counter, 1), false)?;
    let marker = format!(r#"{{"launch":"zero","digest":"x","crashes":{}}}"#, u64::MAX);
    fs::write(&files.path, marker).map_err(|e| Error::Marker(e.to_string()))?;
    let skipped = files.begin(&publish(Fixture::Counter, 1), false);
    assert_eq!(skipped, Err(Error::Skipped("files".into())));
    files.begin(&publish(Fixture::Counter, 1), true)
}

#[test]
fn a_mod_that_cannot_be_marked_loads_when_the_person_asks() {
    let root = Root::new("full");
    // No folder can be made here, as on a full disk.
    fs::write(&root.0, b"").unwrap_or_else(|e| panic!("{e}"));
    let files = guard(&root.0, "files", "one");
    let publish = publish(Fixture::Counter, 1);
    let refused = files.begin(&publish, false);
    assert!(matches!(refused, Err(Error::Marker(_))), "{refused:?}");
    assert_eq!(files.begin(&publish, true), Ok(()));
    fs::remove_file(&root.0).ok();
}
