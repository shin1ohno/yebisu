use super::*;
use std::{
    fs,
    time::{Duration, Instant},
};

fn fixture(name: &str) -> (Store, Identity) {
    let root =
        std::env::temp_dir().join(format!("yebisu-entry-worker-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    (
        Store { root: root.clone() },
        Identity {
            root,
            target: "a@h:22".into(),
            editor_epoch: 1,
            edit_revision: 1,
        },
    )
}

fn receive(worker: &Worker) -> Result<Reply> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(reply) = worker.poll()? {
            return Ok(reply);
        }
        if Instant::now() >= until {
            return Err(Error::SettingsFileWorker);
        }
        thread::yield_now();
    }
}

#[test]
fn a_reply_raises_the_wake_of_the_thread_that_asked() -> Result<()> {
    let (store, identity) = fixture("wake");
    store.save_with_name(&identity.target, None)?;
    let wake = crate::wake::tests::installed();
    let worker = Worker::start()?;
    worker.submit(Request::Load(identity))?;
    crate::wake::tests::wait_raised(&wake);
    assert!(worker.poll()?.is_some(), "raised before the reply was sent");
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn saves_exact_bytes_and_reads_back() -> Result<()> {
    let (store, identity) = fixture("round");
    store.save_with_name(&identity.target, None)?;
    let worker = Worker::start()?;
    let file = SettingsFile {
        path: "/tmp/two  spaces-and-hyphens".into(),
        reader_approved: true,
    };
    for _ in 0..1024 {
        worker.submit(Request::Load(identity.clone()))?;
        let (token, _) = receive(&worker)?.result?;
        worker.submit(Request::Save(identity.clone(), token, file.clone()))?;
        let reply = receive(&worker)?;
        assert_eq!(reply.identity, identity);
        match reply.result {
            Ok((_, saved)) => {
                assert_eq!(saved, Some(file));
                fs::remove_dir_all(&store.root)?;
                return Ok(());
            }
            Err(Error::SettingsFileStale) => thread::yield_now(),
            Err(error) => return Err(error),
        }
    }
    Err(Error::SettingsFileStale)
}

#[test]
fn mismatched_identity_never_writes_the_token_target() -> Result<()> {
    let (store, mut identity) = fixture("wrong-target");
    store.save_with_name("a@h:22", None)?;
    store.save_with_name("b@h:22", None)?;
    let (token, _) = store.load_settings_file("a@h:22")?;
    identity.target = "b@h:22".into();
    let reply = execute(Request::Save(
        identity,
        token,
        SettingsFile {
            path: "/tmp/config".into(),
            reader_approved: true,
        },
    ));
    assert!(matches!(reply.result, Err(Error::SettingsFileStale)));
    assert_eq!(store.load_settings_file("a@h:22")?.1, None);
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn corrupt_sidecar_is_reported_without_overwrite() -> Result<()> {
    let (store, identity) = fixture("corrupt");
    store.save_with_name(&identity.target, None)?;
    let path = store.root.join("yebisu-host-settings-files.json");
    fs::write(&path, b"bad")?;
    let reply = execute(Request::Load(identity));
    assert!(reply.result.is_err());
    assert_eq!(fs::read(path)?, b"bad");
    fs::remove_dir_all(&store.root)?;
    Ok(())
}

#[test]
fn full_or_disconnected_worker_reports_a_fixed_failure() -> Result<()> {
    let (_, identity) = fixture("bounded");
    let (input, requests) = mpsc::sync_channel(1);
    let (replies, output) = mpsc::sync_channel(1);
    let worker = Worker { input, output };
    worker.submit(Request::Load(identity.clone()))?;
    assert!(matches!(
        worker.submit(Request::Load(identity.clone())),
        Err(Error::SettingsFileWorker)
    ));
    drop(requests);
    assert!(matches!(
        worker.submit(Request::Load(identity)),
        Err(Error::SettingsFileWorker)
    ));
    drop(replies);
    assert!(matches!(worker.poll(), Err(Error::SettingsFileWorker)));
    Ok(())
}
