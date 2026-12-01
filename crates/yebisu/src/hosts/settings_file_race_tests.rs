use super::{SettingsFile, Store};
use crate::Result;
use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};

fn fixture(name: &str) -> Store {
    let root =
        std::env::temp_dir().join(format!("yebisu-consent-race-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    Store { root }
}

#[test]
fn paused_old_save_cannot_restore_a_readded_target() -> Result<()> {
    let store = fixture("old-token");
    store.save("a@h:22")?;
    let (token, _) = store.load_settings_file("a@h:22")?;
    let barrier = Arc::new(Barrier::new(2));
    let thread_barrier = barrier.clone();
    let root = store.root.clone();
    let worker = thread::spawn(move || {
        thread_barrier.wait();
        Store { root }.set_settings_file(
            &token,
            &SettingsFile {
                path: "/tmp/config".into(),
                reader_approved: true,
            },
        )
    });
    store.delete("a@h:22", None)?;
    store.save("a@h:22")?;
    barrier.wait();
    let result = worker
        .join()
        .map_err(|_| std::io::Error::other("worker panicked"))?;
    assert!(result.is_err());
    assert_eq!(store.load_settings_file("a@h:22")?.1, None);
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn failed_delete_invalidates_the_issued_token() -> Result<()> {
    let store = fixture("failed-delete");
    store.save("a@h:22")?;
    let (token, _) = store.load_settings_file("a@h:22")?;
    fs::write(store.root.join("yebisu-host-settings-files.json"), b"bad")?;
    assert!(store.delete("a@h:22", None).is_err());
    fs::remove_file(store.root.join("yebisu-host-settings-files.json"))?;
    assert!(
        store
            .set_settings_file(
                &token,
                &SettingsFile {
                    path: "/tmp/config".into(),
                    reader_approved: true
                }
            )
            .is_err()
    );
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn guard_exhaustion_and_poison_fail_closed_in_fresh_processes() -> Result<()> {
    const CHILD: &str = "YEBISU_GUARD_TEST_CHILD";
    if let Ok(mode) = std::env::var(CHILD) {
        if mode == "exhaust" {
            super::settings_file_guard::exhaust_for_test();
            let guard = super::settings_file_guard::lock()?;
            assert!(guard.retire().is_err());
            assert!(super::settings_file_guard::current_epoch().is_none());
        } else {
            let result = thread::spawn(|| {
                if let Ok(_guard) = super::settings_file_guard::lock() {
                    panic!("intentional poison");
                }
            })
            .join();
            assert!(result.is_err());
            assert!(super::settings_file_guard::current_epoch().is_none());
            assert!(super::settings_file_guard::lock().is_err());
        }
        return Ok(());
    }
    for mode in ["exhaust", "poison"] {
        let status = std::process::Command::new(std::env::current_exe()?)
            .arg("--exact")
            .arg("hosts::settings_file_race_tests::guard_exhaustion_and_poison_fail_closed_in_fresh_processes")
            .env(CHILD, mode)
            .status()?;
        assert!(status.success(), "{mode} child failed");
    }
    Ok(())
}

pub(super) fn save_fixture(store: &Store, target: &str, file: &SettingsFile) -> Result<()> {
    for _ in 0..1024 {
        let (token, _) = store.load_settings_file(target)?;
        match store.set_settings_file(&token, file) {
            Ok(()) => return Ok(()),
            Err(crate::Error::SettingsFileStale) => thread::yield_now(),
            Err(error) => return Err(error),
        }
    }
    Err(crate::Error::SettingsFileStale)
}

#[test]
fn completed_save_is_forgotten_by_later_delete() -> Result<()> {
    let store = fixture("save-first");
    store.save("a@h:22")?;
    let file = SettingsFile {
        path: "/tmp/config".into(),
        reader_approved: true,
    };
    let barrier = Arc::new(Barrier::new(2));
    let worker_barrier = barrier.clone();
    let root = store.root.clone();
    let worker = thread::spawn(move || {
        let store = Store { root };
        let result = save_fixture(&store, "a@h:22", &file);
        worker_barrier.wait();
        result
    });
    barrier.wait();
    worker
        .join()
        .map_err(|_| std::io::Error::other("worker panicked"))??;
    store.delete("a@h:22", None)?;
    store.save("a@h:22")?;
    assert_eq!(store.load_settings_file("a@h:22")?.1, None);
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn concurrent_add_delete_and_old_save_leave_no_orphan_approval() -> Result<()> {
    let store = fixture("parallel-mutations");
    store.save("a@h:22")?;
    let (token, _) = store.load_settings_file("a@h:22")?;
    let barrier = Arc::new(Barrier::new(4));
    let mut workers = Vec::new();
    for operation in 0..3 {
        let root = store.root.clone();
        let gate = barrier.clone();
        let token = token.clone();
        workers.push(thread::spawn(move || {
            let store = Store { root };
            gate.wait();
            match operation {
                0 => store.save("b@h:22"),
                1 => store.delete("a@h:22", None).map(|_| ()),
                _ => match store.set_settings_file(
                    &token,
                    &SettingsFile {
                        path: "/tmp/config".into(),
                        reader_approved: true,
                    },
                ) {
                    Ok(()) | Err(crate::Error::SettingsFileStale) => Ok(()),
                    Err(error) => Err(error),
                },
            }
        }));
    }
    barrier.wait();
    for worker in workers {
        worker
            .join()
            .map_err(|_| std::io::Error::other("worker panicked"))??;
    }
    let reopened = Store {
        root: store.root.clone(),
    };
    let hosts = reopened.load_hosts()?;
    assert!(!hosts.targets.iter().any(|target| target == "a@h:22"));
    assert!(hosts.targets.iter().any(|target| target == "b@h:22"));
    assert!(reopened.settings_file("a@h:22")?.is_none());
    assert!(
        !store
            .root
            .join("yebisu-host-settings-files.pending")
            .exists()
    );
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn forgetting_an_absent_entry_preserves_other_approval() -> Result<()> {
    let store = fixture("forget-absent");
    store.save("a@h:22")?;
    let file = SettingsFile {
        path: "/tmp/config".into(),
        reader_approved: true,
    };
    save_fixture(&store, "a@h:22", &file)?;
    {
        let guard = super::settings_file_guard::lock()?;
        store.forget_settings_file_locked("absent@h:22", &guard)?;
    }
    assert_eq!(store.settings_file("a@h:22")?, Some(file));
    fs::remove_dir_all(&store.root)?;
    Ok(())
}
