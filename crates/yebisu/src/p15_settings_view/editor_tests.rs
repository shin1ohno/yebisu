use super::*;
use crate::hosts::Store;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn fixture(name: &str) -> Result<(Store, Coordinator)> {
    let root =
        std::env::temp_dir().join(format!("yebisu-entry-editor-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    store.save_with_name("a@h:22", None)?;
    let mut editor = Coordinator::default();
    editor.open(root, "a@h:22".into())?;
    settle(&mut editor)?;
    Ok((store, editor))
}

fn settle(editor: &mut Coordinator) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    while editor.flight.is_some() || editor.pending_revoke.is_some() {
        editor.poll()?;
        if Instant::now() >= until {
            return Err(Error::SettingsFileWorker);
        }
        thread::yield_now();
    }
    Ok(())
}

#[test]
fn approval_requires_explicit_save_and_off_revokes() -> Result<()> {
    let (store, mut editor) = fixture("approval")?;
    let draft = editor.draft.as_ref().ok_or(Error::SettingsFileStale)?;
    assert!(!draft.approved);
    assert!(editor.ready_read.is_none());
    editor.edit_path("/tmp/a  b-c".into())?;
    editor.approve(true)?;
    assert!(editor.ready_read.is_none());
    editor.save(true)?;
    settle(&mut editor)?;
    assert!(editor.ready_read.is_some());
    assert_eq!(
        store.load_settings_file("a@h:22")?.1,
        Some(SettingsFile {
            path: "/tmp/a  b-c".into(),
            reader_approved: true
        })
    );
    editor.approve(false)?;
    assert!(editor.ready_read.is_none());
    settle(&mut editor)?;
    assert_eq!(
        store.load_settings_file("a@h:22")?.1,
        Some(SettingsFile {
            path: "/tmp/a  b-c".into(),
            reader_approved: false
        })
    );
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn failed_revoke_stays_denied_across_close_and_retry() -> Result<()> {
    let (store, mut editor) = fixture("failed-revoke")?;
    editor.edit_path("/tmp/config".into())?;
    editor.approve(true)?;
    editor.save(true)?;
    settle(&mut editor)?;
    let path = store.root.join("yebisu-host-settings-files.json");
    let backup = fs::read(&path)?;
    fs::write(&path, b"bad")?;
    editor.approve(false)?;
    settle(&mut editor)?;
    assert_eq!(
        editor.draft.as_ref().map(|draft| draft.state),
        Some(IoState::NotSaved)
    );
    editor.retire();
    fs::write(&path, backup)?;
    editor.open(store.root.clone(), "a@h:22".into())?;
    settle(&mut editor)?;
    assert_eq!(
        editor.draft.as_ref().map(|draft| draft.state),
        Some(IoState::NotSaved)
    );
    assert!(editor.approve(true).is_err());
    assert!(editor.ready_read.is_none());
    editor.retry_revoke()?;
    settle(&mut editor)?;
    assert!(
        !store
            .load_settings_file("a@h:22")?
            .1
            .ok_or(Error::SettingsFileStale)?
            .reader_approved
    );
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn accepted_save_finishes_after_editor_retirement_without_read() -> Result<()> {
    let (store, mut editor) = fixture("retirement")?;
    editor.edit_path("/tmp/config".into())?;
    editor.approve(true)?;
    editor.save(true)?;
    editor.retire();
    settle(&mut editor)?;
    assert!(editor.ready_read.is_none());
    assert!(
        store
            .load_settings_file("a@h:22")?
            .1
            .ok_or(Error::SettingsFileStale)?
            .reader_approved
    );
    fs::remove_dir_all(&store.root)?;
    Ok(())
}
