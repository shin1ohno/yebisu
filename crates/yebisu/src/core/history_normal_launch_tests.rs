//! Verify the opt-in boundary using the real adapters and private peer.
use super::{
    SessionLists, SessionTarget, connect_history_stream, history_transport, vacate::Removal,
};
use crate::{core_mock::Host, history_device::Manifest};
use std::{
    io::{BufRead, BufReader, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const MANIFEST: &str = r#"{"run_id":"normal-proof","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000,"fixture_timeout":7860}"#;

#[test]
fn no_qa_environment_opens_no_history_writer() -> crate::Result<()> {
    let root = std::env::temp_dir().join(format!(
        "history-normal-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&root)?;
    let path = root.join("history.jsonl");
    let start = |_: Manifest| -> crate::Result<_> {
        Ok(crate::observation::Observation::history_at(
            path.clone(),
            "normal-proof".into(),
            "launch".into(),
        ))
    };
    let absent = crate::history_device::start_requested(None, start)?;
    assert!(
        absent.is_none(),
        "absent QA must not open an observation writer"
    );
    assert!(
        !path.exists(),
        "absent QA must not open an observation writer"
    );
    let present =
        crate::history_device::start_requested(Some(std::ffi::OsStr::new(MANIFEST)), start)?
            .ok_or(crate::Error::HistoryObservation("QA writer missing"))?;
    assert!(present.try_record(serde_json::json!({"kind":"proof"})));
    present
        .flush(Duration::from_secs(3))
        .map_err(|_| crate::Error::HistoryObservation("QA writer flush failed"))?;
    let record: serde_json::Value = serde_json::from_str(std::fs::read_to_string(&path)?.trim())
        .map_err(|_| crate::Error::HistoryObservation("invalid test writer record"))?;
    assert_eq!(record["kind"], "proof");
    drop(present);
    std::fs::remove_file(path)?;
    std::fs::remove_dir(root)?;
    Ok(())
}

fn transport_case(enabled: bool) -> crate::Result<()> {
    let (client, mut peer) = std::os::unix::net::UnixStream::pair()?;
    client.set_read_timeout(Some(Duration::from_millis(10)))?;
    let (done, wait) = mpsc::channel();
    let server = std::thread::spawn(move || -> crate::Result<()> {
        let mut reader = BufReader::new(peer.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let hello: serde_json::Value = serde_json::from_str(&line)
            .map_err(|_| crate::Error::HistoryObservation("invalid test hello"))?;
        let reply = serde_json::json!({"jsonrpc":"2.0","id":hello["id"],"result":{
            "generation":1,"version":"0.1.13","framed":true,"features":[],
            "core":{"id":"c0ffee","name":"private-peer"},
            "methods":sheprd_core_client::Method::ALL.iter().map(|method| method.as_str()).collect::<Vec<_>>()}});
        writeln!(peer, "{reply}")?;
        let _ = wait.recv_timeout(Duration::from_secs(10));
        Ok(())
    });
    assert!(history_transport::current_snapshot().is_err());
    assert_eq!(history_transport::observed_created(), 0);
    let backend = connect_history_stream(client, enabled)?;
    if enabled {
        assert_eq!(history_transport::observed_created(), 1);
        assert!(
            history_transport::current_snapshot()?.is_some(),
            "QA must register the observed transport"
        );
    } else {
        assert_eq!(
            history_transport::observed_created(),
            0,
            "no QA must not construct an observed wrapper"
        );
        assert!(
            history_transport::current_snapshot().is_err(),
            "no QA must leave transport unwrapped and unregistered"
        );
    }
    drop(backend);
    let _ = done.send(());
    server
        .join()
        .map_err(|_| crate::Error::HistoryObservation("test peer panicked"))??;
    Ok(())
}

#[test]
fn transport_observation_exists_only_for_qa() -> crate::Result<()> {
    // Accounting is thread-local and intentionally has no reset in production.
    for enabled in [false, true] {
        std::thread::spawn(move || transport_case(enabled))
            .join()
            .map_err(|_| crate::Error::HistoryObservation("transport test panicked"))??;
    }
    Ok(())
}

fn labelled(host: &Host) -> Vec<String> {
    (1..=128)
        .map(|index| format!("t{index}"))
        .filter(|id| host.doc().labels(id).get("yebisu.history.run").is_some())
        .collect()
}

// Used only by the external guard mutation, never by the unmodified path.
#[allow(dead_code)]
pub(super) fn forced_qa() -> Option<Arc<crate::history_device::HistoryQa>> {
    let manifest = Manifest::parse(MANIFEST).ok()?;
    let (sender, receiver) = mpsc::sync_channel(256);
    let _ = Box::leak(Box::new(receiver));
    Some(Arc::new(crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "mutation".into(),
    }))
}

#[test]
fn normal_worker_creates_no_history_fixture_terminals() -> crate::Result<()> {
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let stop = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker_ready = ready.clone();
    let (sender, receiver) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        crate::history_device::set_test_active(None);
        let live = Arc::new(Mutex::new(crate::live::Live::default()));
        let sessions = Arc::new(Mutex::new(SessionLists::default()));
        let removal = Mutex::<Option<Removal>>::new(None);
        let epoch = AtomicU64::new(0);
        let column = crate::shell::single_pane::Mailbox::detached();
        let target = SessionTarget {
            host: "host".into(),
            name: "owned".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        };
        super::worker::run(
            backend,
            target,
            7,
            (&live, &sessions, &removal),
            (&worker_stop, &epoch, &column, &worker_ready),
            (receiver, None),
            (
                None,
                super::worker::Hooks {
                    // The test sets `stop` without the session's signal.
                    plan: super::worker::WorkerPlan {
                        idle: Duration::from_millis(10),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
        )
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready.load(Ordering::Acquire) && !worker.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    stop.store(true, Ordering::Release);
    drop(sender);
    let result = worker
        .join()
        .map_err(|_| crate::Error::HistoryObservation("normal worker panicked"))?;
    assert!(
        labelled(&host).is_empty(),
        "normal launch spawned a labelled history fixture"
    );
    assert!(
        ready.load(Ordering::Acquire),
        "normal worker did not reach attachment"
    );
    result?;
    let (backend, _) = host.recorded(false)?;
    let manifest = Manifest::parse(MANIFEST)?;
    let (_workspace, lease) = super::history_device::fixture_workspace(&backend, &manifest)?;
    assert_eq!(
        labelled(&host).len(),
        5,
        "QA positive control must spawn four targets and parking"
    );
    drop(lease);
    Ok(())
}
