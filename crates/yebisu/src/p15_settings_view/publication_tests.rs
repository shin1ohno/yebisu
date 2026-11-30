use super::*;
use crate::{
    Error, Result,
    host_settings::{
        ConfigPath, HostId, Snapshot,
        authority::Selection,
        parse,
        test_support::{HOST, PATH, retained},
    },
    hosts::Store,
    p15_settings_view::{STATE_NOTE, editor::IoState, host_settings_texts},
};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn settle(coordinator: &mut Coordinator) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        coordinator.poll()?;
        if coordinator
            .draft
            .as_ref()
            .is_some_and(|draft| matches!(draft.state, IoState::Saved | IoState::NotSaved))
        {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(Error::SettingsFileWorker);
        }
        thread::yield_now();
    }
}

fn prepared(name: &str) -> Result<(Store, Coordinator, Fence, Status)> {
    let root = std::env::temp_dir().join(format!("yebisu-p15-fence-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    store.save_with_name(HOST, None)?;
    if name == "shared-delete" {
        store.save_with_name("other@127.0.0.1:2222", None)?;
    }
    let mut coordinator = Coordinator::default();
    coordinator.open(root, HOST.to_owned())?;
    settle(&mut coordinator)?;
    coordinator.edit_path(PATH.into())?;
    coordinator.approve(true)?;
    coordinator.save(true)?;
    settle(&mut coordinator)?;
    let editor = coordinator
        .ready_read
        .take()
        .ok_or(Error::SettingsFileStale)?;
    let owner = owner();
    let (credential, trust) = owner.revisions().map_err(|_| Error::SettingsFileStale)?;
    owner.retain(retained(HOST, credential, trust));
    assert!(owner.bind(HOST, 5));
    owner
        .select(Selection {
            host: HOST.into(),
            path: Some(PATH.into()),
            reader_approved: true,
        })
        .map_err(|_| Error::SettingsFileStale)?;
    let request = Identity {
        host: HostId::new(HOST).map_err(|_| Error::SettingsFileStale)?,
        connection_generation: 5,
        request_id: 1,
        path: ConfigPath::new(PATH).map_err(|_| Error::SettingsFilePath)?,
    };
    let (contents, expected): (&[u8], &str) = if name.ends_with("-false") {
        (
            b"[experimental]\npane_history = false\n",
            "experimental.pane_history = false",
        )
    } else if name.ends_with("-unset") {
        (
            b"[experimental]\n",
            "experimental.pane_history is not set in this file",
        )
    } else {
        (
            b"[experimental]\npane_history = true\n",
            "experimental.pane_history = true",
        )
    };
    let status = Status {
        unavailable: None,
        state: State::Finished(Snapshot {
            identity: request,
            file: parse(Some(contents)),
        }),
    };
    let fence = Fence::capture(editor, &coordinator, 5, &status).ok_or(Error::SettingsFileStale)?;
    let shown = fence
        .project(&coordinator, true, HOST, 5, &status, Some(PATH))
        .ok_or(Error::SettingsFileStale)?;
    assert_eq!(shown.detail.as_deref(), Some(expected));
    assert!(host_settings_texts(&shown).contains(&expected));
    Ok((store, coordinator, fence, status))
}

#[test]
fn completed_values_are_suppressed_for_each_invalidation() -> Result<()> {
    const CHILD: &str = "YEBISU_FENCE_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe()?).arg("--exact").arg("p15_settings_view::publication::tests::completed_values_are_suppressed_for_each_invalidation").env(CHILD, "1").status()?;
        assert!(status.success());
        return Ok(());
    }
    for case in [
        "trust",
        "trust-false",
        "key",
        "key-unset",
        "view",
        "reopen",
        "shared-delete",
        "failed-delete",
        "path",
        "path-revert",
        "off",
        "off-failure",
        "disconnect",
        "host",
        "generation",
    ] {
        let (store, mut coordinator, fence, status) = prepared(case)?;
        match case {
            "trust" | "trust-false" => owner().bump_trust(),
            "key" | "key-unset" => owner().bump_credential(),
            "view" => owner().deselect(),
            "reopen" => {
                coordinator.retire();
                coordinator.open(store.root.clone(), HOST.into())?;
                assert!(
                    fence
                        .project(&coordinator, true, HOST, 5, &status, Some(PATH))
                        .is_none()
                );
                settle(&mut coordinator)?;
            }
            "shared-delete" => {
                let stamp = owner().view_stamp();
                store.delete(HOST, None)?;
                assert_eq!(
                    owner().view_stamp(),
                    stamp,
                    "shared pin must not bump trust"
                );
            }
            "failed-delete" => {
                fs::write(store.root.join("yebisu-host-settings-files.json"), b"bad")?;
                assert!(store.delete(HOST, None).is_err());
            }
            "path" => coordinator.edit_path("/tmp/changed".into())?,
            "path-revert" => {
                coordinator.edit_path("/tmp/changed".into())?;
                coordinator.edit_path(PATH.into())?;
            }
            "off" => coordinator.approve(false)?,
            "off-failure" => {
                fs::write(store.root.join("yebisu-host-settings-files.json"), b"bad")?;
                coordinator.approve(false)?;
                settle(&mut coordinator)?;
                assert_eq!(
                    coordinator.draft.as_ref().map(|draft| draft.state),
                    Some(IoState::NotSaved)
                );
            }
            _ => {}
        }
        let connected = case != "disconnect";
        let host = if case == "host" {
            "other@localhost"
        } else {
            HOST
        };
        let generation = if case == "generation" { 6 } else { 5 };
        let suppressed = projected_display(Projection {
            fence: Some(&fence),
            coordinator: &coordinator,
            active: true,
            connected,
            target: host,
            generation,
            status: &status,
            path: Some(PATH),
            preview: "Unavailable",
        });
        assert_eq!(suppressed.detail, None, "{case}");
        let texts = host_settings_texts(&suppressed);
        assert!(
            !texts.iter().any(|text| text.contains("pane_history")),
            "{case}"
        );
        assert!(texts.contains(&STATE_NOTE));
        if case == "off" {
            let until = Instant::now() + Duration::from_secs(5);
            while coordinator
                .draft
                .as_ref()
                .is_some_and(|draft| draft.state == IoState::Saving)
            {
                coordinator.poll()?;
                assert!(Instant::now() < until);
                thread::yield_now();
            }
        }
        owner().deselect();
        drop(coordinator);
        fs::remove_dir_all(&store.root)?;
    }
    Ok(())
}
