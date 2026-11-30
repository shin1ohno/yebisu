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

fn isolated(name: &str, run: impl FnOnce() -> Result<()>) -> Result<()> {
    const CHILD: &str = "YEBISU_EDITOR_TEST_CHILD";
    if std::env::var(CHILD).ok().as_deref() == Some(name) {
        return run();
    }
    let test = format!("p15_settings_view::editor::tests::{name}");
    let status = std::process::Command::new(std::env::current_exe()?)
        .arg("--exact")
        .arg(test)
        .env(CHILD, name)
        .status()?;
    if !status.success() {
        return Err(std::io::Error::other("isolated editor test failed").into());
    }
    Ok(())
}

#[test]
fn approval_requires_explicit_save_and_off_revokes() -> Result<()> {
    isolated("approval_requires_explicit_save_and_off_revokes", || {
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
    })
}

#[test]
fn loading_an_approved_entry_never_mints_read_intent() -> Result<()> {
    isolated("loading_an_approved_entry_never_mints_read_intent", || {
        let (store, mut editor) = fixture("approved-load")?;
        editor.edit_path("/tmp/config".into())?;
        editor.approve(true)?;
        editor.save(true)?;
        settle(&mut editor)?;
        assert!(editor.ready_read.is_some());
        editor.retire();
        editor.open(store.root.clone(), "a@h:22".into())?;
        settle(&mut editor)?;
        assert_eq!(
            editor.draft.as_ref().map(|draft| draft.approved),
            Some(true)
        );
        assert!(editor.ready_read.is_none());
        editor.read_again()?;
        assert!(editor.ready_read.is_some());
        fs::remove_dir_all(&store.root)?;
        Ok(())
    })
}

#[test]
fn rejected_input_discards_an_already_ready_read() -> Result<()> {
    isolated("rejected_input_discards_an_already_ready_read", || {
        let (store, mut editor) = fixture("invalid-ready")?;
        editor.edit_path("/tmp/config".into())?;
        editor.approve(true)?;
        editor.save(true)?;
        settle(&mut editor)?;
        assert!(editor.ready_read.is_some());
        editor.reject_input()?;
        assert!(editor.ready_read.is_none());
        assert!(editor.read_again().is_err());
        fs::remove_dir_all(&store.root)?;
        Ok(())
    })
}

#[test]
fn failed_revoke_stays_denied_across_close_and_retry() -> Result<()> {
    isolated("failed_revoke_stays_denied_across_close_and_retry", || {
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
    })
}

#[test]
fn accepted_save_finishes_after_editor_retirement_without_read() -> Result<()> {
    isolated(
        "accepted_save_finishes_after_editor_retirement_without_read",
        || {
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
        },
    )
}

#[gpui::test]
fn disconnected_save_and_read_uses_the_real_field_and_stays_local(cx: &mut gpui::TestAppContext) {
    use crate::{app::Smoke, settings_pages::Page};
    use gpui::{px, size};
    let root = std::env::temp_dir().join(format!("yebisu-entry-click-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    assert!(store.save_with_name("tester@127.0.0.1:2222", None).is_ok());
    if let Ok(mut selected) = crate::p15_settings_view::TEST_ROOT.lock() {
        *selected = Some(root.clone());
    } else {
        panic!("fixture root lock");
    }
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(1000.)));
    view.update(cx, |this, _| {
        this.terminal.reconnect.target = "tester@127.0.0.1:2222".into();
        this.terminal.live.connected = false;
        this.settings_page = Page::Appearance;
    });
    cx.run_until_parked();
    let Some(open) = cx.debug_bounds("open-settings") else {
        panic!("settings entry")
    };
    cx.simulate_click(open.center(), Default::default());
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        view.update(cx, |this, cx| this.poll_host_entry(cx));
        if view.update(cx, |this, _| {
            this.host_entry
                .draft
                .as_ref()
                .is_some_and(|draft| draft.state == IoState::Saved)
        }) {
            break;
        }
        assert!(Instant::now() < until);
        cx.run_until_parked();
        thread::yield_now();
    }
    cx.run_until_parked();
    let Some(path) = cx.debug_bounds("host-settings-path") else {
        panic!("path field")
    };
    eprintln!("entry-field bounds={path:?}");
    cx.simulate_click(path.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, _| {
            eprintln!(
                "entry-field focus={:?} modal={} page={:?}",
                this.host_entry_focus
                    .as_ref()
                    .map(|focus| focus.is_focused(window)),
                this.settings_modal,
                this.settings_page
            )
        });
    });
    cx.simulate_input("/tmp/two  spaces-cfg");
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        eprintln!(
            "field contents={:?}",
            this.host_entry_field
                .as_ref()
                .map(|field| field.read(cx).text().to_owned())
        );
        let draft = this.host_entry.draft.as_ref();
        assert_eq!(
            draft.map(|draft| draft.path.as_str()),
            Some("/tmp/two  spaces-cfg"),
            "typed path did not reach editor"
        );
    });
    let Some(approval) = cx.debug_bounds("host-settings-approval") else {
        panic!("approval")
    };
    cx.simulate_click(approval.center(), Default::default());
    cx.run_until_parked();
    view.update(cx, |this, _| {
        assert!(
            this.host_entry
                .draft
                .as_ref()
                .is_some_and(|draft| draft.approved),
            "approval click did not toggle"
        );
    });
    let Some(save) = cx.debug_bounds("host-settings-save") else {
        panic!("save")
    };
    cx.simulate_click(save.center(), Default::default());
    loop {
        view.update(cx, |this, cx| this.poll_host_entry(cx));
        if store
            .load_settings_file("tester@127.0.0.1:2222")
            .ok()
            .and_then(|entry| entry.1)
            .is_some_and(|file| file.reader_approved)
        {
            break;
        }
        assert!(Instant::now() < until);
        cx.run_until_parked();
        thread::yield_now();
    }
    view.update(cx, |this, cx| {
        this.poll_host_entry(cx);
        assert!(!this.terminal.live.connected);
        assert_eq!(this.host_settings_status().1.detail, None);
        assert!(
            this.host_settings_status()
                .1
                .status
                .contains("Disconnected")
        );
    });
    if let Ok(mut selected) = crate::p15_settings_view::TEST_ROOT.lock() {
        *selected = None;
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn entry_fixture_gate_allows_only_its_two_targets() {
    use crate::p15_settings_view::{ENTRY_ALPHA, ENTRY_BETA, entry_fixture_connect};
    use std::cell::Cell;
    for target in [ENTRY_ALPHA, ENTRY_BETA] {
        assert_eq!(entry_fixture_connect(true, target, || Ok(7)).ok(), Some(7));
    }
    for other in ["qa-alpha", "qa@other.p15-entry.invalid", "user@host"] {
        let called = Cell::new(false);
        let result = entry_fixture_connect(true, other, || {
            called.set(true);
            Ok(7)
        });
        assert!(matches!(result, Err(Error::SettingsFileFixtureTarget)));
        assert!(!called.get());
        assert_eq!(entry_fixture_connect(false, other, || Ok(7)).ok(), Some(7));
    }
}

#[test]
fn off_during_pending_approved_save_finishes_with_revocation() -> Result<()> {
    isolated(
        "off_during_pending_approved_save_finishes_with_revocation",
        || {
            let (store, mut editor) = fixture("save-then-off")?;
            editor.edit_path("/tmp/pending".into())?;
            editor.approve(true)?;
            editor.save(true)?;
            editor.approve(false)?;
            assert!(editor.ready_read.is_none());
            settle(&mut editor)?;
            let saved = store
                .load_settings_file("a@h:22")?
                .1
                .ok_or(Error::SettingsFileStale)?;
            assert_eq!(saved.path, "/tmp/pending");
            assert!(!saved.reader_approved);
            assert!(editor.ready_read.is_none());
            fs::remove_dir_all(&store.root)?;
            Ok(())
        },
    )
}

#[test]
fn failed_revocation_stays_denied_after_host_switch() -> Result<()> {
    isolated("failed_revocation_stays_denied_after_host_switch", || {
        let (store, mut editor) = fixture("denied-switch")?;
        store.save_with_name("b@h:22", None)?;
        editor.open(store.root.clone(), "a@h:22".into())?;
        settle(&mut editor)?;
        editor.edit_path("/tmp/config".into())?;
        editor.approve(true)?;
        editor.save(true)?;
        settle(&mut editor)?;
        let path = store.root.join("yebisu-host-settings-files.json");
        let backup = fs::read(&path)?;
        fs::write(&path, b"bad")?;
        editor.approve(false)?;
        settle(&mut editor)?;
        fs::write(&path, backup)?;
        editor.open(store.root.clone(), "b@h:22".into())?;
        settle(&mut editor)?;
        editor.open(store.root.clone(), "a@h:22".into())?;
        settle(&mut editor)?;
        assert!(editor.is_denied());
        assert!(editor.ready_read.is_none());
        assert_eq!(
            editor.draft.as_ref().map(|draft| draft.approved),
            Some(false)
        );
        assert_eq!(
            editor.draft.as_ref().map(|draft| draft.path.as_str()),
            Some("/tmp/config")
        );
        fs::remove_dir_all(&store.root)?;
        Ok(())
    })
}

#[test]
fn failed_off_then_new_coordinator_loads_disk_on_without_a_read() -> Result<()> {
    isolated(
        "failed_off_then_new_coordinator_loads_disk_on_without_a_read",
        || {
            let (store, mut editor) = fixture("failed-relaunch")?;
            editor.edit_path("/tmp/config".into())?;
            editor.approve(true)?;
            editor.save(true)?;
            settle(&mut editor)?;
            let path = store.root.join("yebisu-host-settings-files.json");
            let backup = fs::read(&path)?;
            fs::write(&path, b"bad")?;
            editor.approve(false)?;
            settle(&mut editor)?;
            assert!(editor.is_denied());
            drop(editor);
            fs::write(&path, backup)?;
            let mut next = Coordinator::default();
            next.open(store.root.clone(), "a@h:22".into())?;
            settle(&mut next)?;
            assert_eq!(next.draft.as_ref().map(|draft| draft.approved), Some(true));
            assert!(next.ready_read.is_none());
            fs::remove_dir_all(&store.root)?;
            Ok(())
        },
    )
}

#[test]
fn durable_host_deletion_clears_failed_revocation_denial() -> Result<()> {
    isolated(
        "durable_host_deletion_clears_failed_revocation_denial",
        || {
            let (store, mut editor) = fixture("delete-denial")?;
            editor.edit_path("/tmp/config".into())?;
            editor.approve(true)?;
            editor.save(true)?;
            settle(&mut editor)?;
            let path = store.root.join("yebisu-host-settings-files.json");
            let backup = fs::read(&path)?;
            fs::write(&path, b"bad")?;
            editor.approve(false)?;
            settle(&mut editor)?;
            assert!(editor.is_denied());
            fs::write(&path, backup)?;
            store.delete("a@h:22", None)?;
            editor.retire();
            editor.reconcile_saved_hosts(&store.root, &store.load_hosts()?.targets);
            store.save_with_name("a@h:22", None)?;
            editor.open(store.root.clone(), "a@h:22".into())?;
            settle(&mut editor)?;
            assert!(!editor.is_denied());
            assert_eq!(
                editor.draft.as_ref().and_then(|draft| draft.saved.as_ref()),
                None
            );
            fs::remove_dir_all(&store.root)?;
            Ok(())
        },
    )
}
