//! SH1-499: a pass takes up to `CENSUS_PAGES_PER_PASS` census pages, and
//! each page past the first only while the transport still shows the
//! baseline. A census shorter than one batch must still be cancelled, not
//! recorded, when the fixture changes after its first page.
use super::fixture_workspace;

#[test]
fn a_census_inside_one_batch_is_cancelled_when_the_transport_changes() -> crate::Result<()> {
    std::thread::spawn(|| -> crate::Result<()> {
        use crate::core::history_transport::{Accounting, register};
        use crate::core::worker::Active;
        use crate::core_mock::Host;
        use sheprd_backend::{Size, Terminal as _};
        use sheprd_core_client::frame::{Kind, encode};
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
        use std::time::{Duration, Instant};
        let host = Host::default();
        host.history().enable(100_000);
        let (backend, _) = host.recorded(false)?;
        // 400 rows at 40 live rows: 360 history rows, a census of 10 pages,
        // fewer than one batch takes.
        let manifest = crate::history_device::Manifest::parse(
            r#"{"run_id":"run-5","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":400,"fixture_timeout":7860}"#,
        )?;
        let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
        let id = workspace.tabs[0].layout.ids[0].as_str().to_owned();
        let (events, received) = mpsc::sync_channel(32);
        let qa = crate::history_device::HistoryQa {
            manifest,
            observation: crate::observation::Observation::injected(events),
            launch_id: "test".into(),
        };
        let mut active =
            Active::attach_fixed(&backend, &mut workspace, Size::new(120, 40)?, None, Some(120))?;
        host.history().print(&id, 400);
        let deadline = Instant::now() + Duration::from_secs(10);
        while active.screens[0].scroll.is_none_or(|p| p.history != 360) {
            for update in active.terminals[0].next(Duration::from_millis(5))? {
                active.screens[0].apply(update);
            }
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation("fixture timeout"));
            }
        }
        let visible = active.screens[0].frame.clone();
        let mut accounting = Accounting::default();
        accounting.feed(false, b"{}\n");
        accounting.feed(true, b"{}\n");
        let request = serde_json::json!({"id":1,"method":"terminal.attach","params":{"terminal":id,"cols":120,"rows":40,"history":10000}});
        let answer = serde_json::json!({"id":1,"result":{"channel":7,"terminal":{"address":id}}});
        for (inbound, value) in [(false, request), (true, answer)] {
            let frame = encode(0, Kind::Data, value.to_string().as_bytes())
                .map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
            accounting.feed(inbound, &frame);
        }
        let accounting = Arc::new(Mutex::new(accounting));
        register(accounting.clone(), Arc::new(AtomicBool::new(false)))?;
        let mut driver = super::GateDriver::new(super::GateProgress::new(
            "target".into(),
            "parking".into(),
            1,
        )?);
        driver.progress.start_scan()?;
        driver.baseline = Some(vec![(1, 0)]);
        active.start_census(0, 400, 360)?;
        let data = encode(7, Kind::Data, b"late")
            .map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
        accounting
            .lock()
            .map_err(|_| crate::Error::HistoryObservation("test lock failed"))?
            .feed(true, &data);
        loop {
            if let Err(error) = driver.poll(&mut active, &qa, 7, 1, Some(40)) {
                // A batch that skipped the check would finish all 10 pages in
                // the first pass, record the census and fail differently.
                assert!(error.to_string().contains("census invalidated"), "{error}");
                assert_eq!(active.screens[0].frame, visible);
                break;
            }
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation("cancel timeout"));
            }
        }
        assert!(
            received.try_iter().all(|event| event["kind"] != "pane-census"),
            "a census the transport invalidated was recorded"
        );
        Ok(())
    })
    .join()
    .map_err(|_| crate::Error::HistoryObservation("driver test panicked"))?
}
