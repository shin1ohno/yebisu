//! The key bar's file: what is written, what is kept, and what is refused.
use super::super::{
    SaveStatus, SettingsHost, Values,
    tests::{directory, wait},
};
use super::*;
use gpui::AppLifecyclePhase;
use std::path::PathBuf;
use yebisu_parity::key_rows::{Draft, Entry, Sends, Surface, Zone};

fn open(root: &Path) -> SettingsHost {
    let mut host = SettingsHost::open(root.into()).unwrap_or_else(|e| panic!("{e}"));
    wait(&mut host, |h| h.key_rows.state != State::Loading);
    host
}

fn file(root: &Path) -> PathBuf {
    root.join(FILE)
}

fn write(root: &Path, bytes: &[u8]) {
    fs::create_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
    fs::write(file(root), bytes).unwrap_or_else(|e| panic!("{e}"));
}

fn read(root: &Path) -> Vec<u8> {
    fs::read(file(root)).unwrap_or_else(|e| panic!("{e}"))
}

/// The copy of a file that Reset replaced.
fn aside(root: &Path) -> Vec<u8> {
    fs::read(file(root).with_extension("damaged")).unwrap_or_else(|e| panic!("{e}"))
}

fn remove(root: &Path) {
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

fn snippet(text: &str) -> Edit {
    Edit::AddCustom(Draft {
        label: "st".into(),
        name: "Status".into(),
        sends: Sends::Text {
            text: text.into(),
            enter: true,
        },
    })
}

const REMOVE_CTRL: Edit = Edit::Remove {
    surface: Surface::Row,
    entry: Entry::Builtin(0),
};

#[test]
fn no_file_is_written_until_a_person_changes_a_key() {
    let root = directory("key-rows-missing");
    let mut host = open(&root);
    assert!(host.key_rows.can_edit());
    assert_eq!(**host.key_rows.rows(), KeyRows::default());
    host.lifecycle(AppLifecyclePhase::Background);
    host.edit(Values {
        compact: true,
        ..Values::default()
    });
    wait(&mut host, SettingsHost::ready);
    assert!(!file(&root).exists());
    // An edit that changes nothing is no change either.
    let reset = host.key_rows.apply(Edit::ResetAll);
    assert_eq!(reset, Ok(Applied::Nothing));
    assert!(host.key_rows.idle());
    remove(&root);
}

#[test]
fn a_changed_bar_survives_a_restart_and_the_settings_file_is_not_touched() {
    let root = directory("key-rows-restart");
    let mut host = open(&root);
    // Far more than the settings file could hold.
    let long = "x".repeat(4096);
    for edit in [snippet(&long), snippet("git status"), REMOVE_CTRL] {
        let applied = host.key_rows.apply(edit);
        assert!(applied.is_ok(), "{applied:?}");
    }
    assert_eq!(host.save_status(), SaveStatus::Saving);
    wait(&mut host, |h| h.save_status() == SaveStatus::Saved);
    let rows = host.key_rows.rows().clone();
    drop(host);
    let host = open(&root);
    assert_eq!(*host.key_rows.rows(), rows);
    assert_eq!(rows.custom_keys().count(), 2);
    assert!(
        !rows
            .entries(Surface::Row, Zone::Keys)
            .contains(&Entry::Builtin(0))
    );
    assert!(!root.join("yebisu-settings.json").exists());
    assert!(!root.join(PENDING).exists());
    remove(&root);
}

/// docs/p10-settings.md, Persistence contract: never reset silently.
#[test]
fn a_file_this_build_cannot_read_stays_until_reset() {
    let too_long = vec![b' '; 256 * 1024 + 1];
    for bytes in [
        br#"{"version":2,"row":{"keys":["ctrl"]}}"#.as_slice(),
        b"{broken",
        b"",
        &too_long,
    ] {
        let root = directory("key-rows-refused");
        write(&root, bytes);
        let mut host = open(&root);
        assert_eq!(**host.key_rows.rows(), KeyRows::default());
        assert!(host.key_rows.refused().is_some());
        assert_eq!(
            host.key_rows.apply(REMOVE_CTRL),
            Err(yebisu_parity::Error::NotReady("the key bar"))
        );
        host.retry();
        host.lifecycle(AppLifecyclePhase::Background);
        // The other settings still save: the files do not block each other.
        host.edit(Values {
            compact: true,
            ..Values::default()
        });
        wait(&mut host, SettingsHost::ready);
        assert!(matches!(
            host.save_status(),
            SaveStatus::Failed { retry: false, .. }
        ));
        assert_eq!(read(&root), bytes);

        host.key_rows.replace_refused();
        wait(&mut host, |h| h.save_status() == SaveStatus::Saved);
        assert_ne!(read(&root), bytes);
        assert_eq!(aside(&root), bytes, "the damaged file is gone");
        assert_eq!(**open(&root).key_rows.rows(), KeyRows::default());
        remove(&root);
    }
}

/// The last try moved the old file and could not write the new one: the next
/// one finds nothing to move, and writes.
#[test]
fn a_damaged_file_that_was_moved_does_not_stop_the_new_one() {
    let root = directory("key-rows-moved");
    write(&root, b"{broken");
    let mut host = open(&root);
    // Nothing can be written over a directory with something in it.
    let pending = root.join(PENDING);
    fs::create_dir_all(pending.join("x")).unwrap_or_else(|e| panic!("{e}"));
    host.key_rows.replace_refused();
    wait(&mut host, |h| {
        matches!(h.save_status(), SaveStatus::Failed { retry: true, .. })
    });
    assert_eq!(aside(&root), b"{broken");
    assert!(!file(&root).exists(), "fixture: the write went through");
    remove(&pending);
    host.retry();
    wait(&mut host, |h| h.save_status() == SaveStatus::Saved);
    assert_eq!(aside(&root), b"{broken");
    assert_eq!(*open(&root).key_rows.rows(), KeyRows::default().into());
    remove(&root);
}

/// The copy is made before the new file: when it cannot be made, the old
/// file stays, and Retry does both.
#[test]
fn a_damaged_file_is_never_replaced_without_its_copy() {
    let root = directory("key-rows-no-copy");
    write(&root, b"{broken");
    let mut host = open(&root);
    // Nothing can be renamed over a directory with something in it.
    let blocked = file(&root).with_extension("damaged");
    fs::create_dir_all(blocked.join("x")).unwrap_or_else(|e| panic!("{e}"));
    host.key_rows.replace_refused();
    wait(&mut host, |h| {
        matches!(h.save_status(), SaveStatus::Failed { retry: true, .. })
    });
    assert_eq!(read(&root), b"{broken");
    // An edit made meanwhile goes with it.
    assert!(host.key_rows.apply(REMOVE_CTRL).is_ok());
    wait(&mut host, |h| h.key_rows.idle());
    assert_eq!(read(&root), b"{broken");
    remove(&blocked);
    host.retry();
    wait(&mut host, |h| h.save_status() == SaveStatus::Saved);
    assert_eq!(aside(&root), b"{broken");
    let rows = host.key_rows.rows().clone();
    assert_eq!(*open(&root).key_rows.rows(), rows);
    // A later save is no replacement: the copy stays the damaged file's.
    assert!(host.key_rows.apply(snippet("ls")).is_ok());
    wait(&mut host, |h| h.save_status() == SaveStatus::Saved);
    assert_eq!(aside(&root), b"{broken");
    remove(&root);
}

#[test]
fn what_a_later_build_wrote_is_written_back() {
    let root = directory("key-rows-later");
    write(
        &root,
        br#"{"version":1,"theme":"wide","custom":[{"id":1000,"label":"m","macro":[1]}],
            "row":{"keys":["ctrl","dial","custom:1000","more"],"menu":[]}}"#,
    );
    let mut host = open(&root);
    let applied = host.key_rows.apply(REMOVE_CTRL);
    assert_eq!(applied, Ok(Applied::Changed));
    wait(&mut host, |h| h.save_status() == SaveStatus::Saved);
    let saved: serde_json::Value =
        serde_json::from_slice(&read(&root)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved["theme"], "wide");
    assert_eq!(saved["custom"][0]["macro"], serde_json::json!([1]));
    assert_eq!(
        saved["row"]["keys"],
        serde_json::json!(["dial", "custom:1000", "more"])
    );
    remove(&root);
}

#[test]
fn a_failed_write_keeps_the_edit_and_retry_writes_it() {
    let root = directory("key-rows-failed");
    let mut host = open(&root);
    fs::create_dir_all(root.join(PENDING)).unwrap_or_else(|e| panic!("{e}"));
    let applied = host.key_rows.apply(snippet("secret text"));
    assert!(applied.is_ok(), "{applied:?}");
    host.lifecycle(AppLifecyclePhase::Background);
    wait(&mut host, |h| {
        matches!(h.save_status(), SaveStatus::Failed { retry: true, .. })
    });
    let SaveStatus::Failed { reason, .. } = host.save_status() else {
        panic!("not failed");
    };
    assert!(reason.starts_with("Key bar: ") && !reason.contains("secret"));
    // Not tried again by itself.
    host.poll();
    assert!(host.key_rows.idle() && !file(&root).exists());
    fs::remove_dir(root.join(PENDING)).unwrap_or_else(|e| panic!("{e}"));
    host.retry();
    wait(&mut host, |h| h.save_status() == SaveStatus::Saved);
    assert_eq!(open(&root).key_rows.rows(), host.key_rows.rows());
    remove(&root);
}

/// UIKit may stop the app right after the edit.
#[test]
fn an_edit_just_before_the_background_is_written() {
    let root = directory("key-rows-background");
    let mut host = open(&root);
    let applied = host.key_rows.apply(REMOVE_CTRL);
    assert_eq!(applied, Ok(Applied::Changed));
    host.lifecycle(AppLifecyclePhase::Inactive);
    #[cfg(not(target_os = "ios"))]
    assert!(
        host.background.is_some(),
        "no background time was asked for"
    );
    wait(&mut host, |h| h.key_rows.idle());
    #[cfg(not(target_os = "ios"))]
    assert!(host.background.is_none(), "the background time was kept");
    assert_eq!(open(&root).key_rows.rows(), host.key_rows.rows());
    remove(&root);
}

/// The answer for an earlier state does not mark a newer one as saved.
#[test]
fn a_late_answer_does_not_acknowledge_a_newer_edit() {
    let root = directory("key-rows-stale");
    let mut host = open(&root);
    assert!(host.key_rows.apply(REMOVE_CTRL).is_ok());
    host.flush();
    assert!(host.key_rows.apply(snippet("ls")).is_ok());
    wait(&mut host, |h| h.key_rows.idle());
    host.key_rows.completed(1, Ok(()));
    assert_eq!(host.key_rows.saved, 2);
    assert_eq!(open(&root).key_rows.rows(), host.key_rows.rows());
    remove(&root);
}
