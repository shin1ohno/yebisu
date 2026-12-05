//! Review S2 of PR #320: `CENSUS_PAGES_PER_PASS` (16) bounds the census pages
//! one `GateDriver::poll` pass reads across every pane, not each pane's census.
use super::super::fixture_workspace;

/// Two panes of 25 census pages each: the pass that finishes the first census
/// gives the second only what is left of its 16 pages, so no pass reads more
/// than 16 across the panes, and a pass inside one census reads all 16
/// (review S2 of PR #320).
#[test]
fn one_pass_reads_at_most_sixteen_census_pages_across_panes() -> crate::Result<()> {
    std::thread::spawn(|| -> crate::Result<()> {
        use crate::core::history_transport::{Accounting, register};
        use crate::core::worker::{Active, pass_timing};
        use crate::core_mock::Host;
        use sheprd_backend::{Size, Terminal as _};
        use sheprd_core_client::frame::{Kind, encode};
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
        use std::time::{Duration, Instant};
        let host = Host::default();
        host.history().enable(100_000);
        let (backend, _) = host.recorded(false)?;
        // 1,000 rows at 40 live rows: 960 history rows, 25 census pages a pane.
        let manifest = crate::history_device::Manifest::parse(
            r#"{"run_id":"run-6","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":2,"columns":120,"emitted_rows":1000,"fixture_timeout":7860}"#,
        )?;
        let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
        let ids = workspace.tabs[0]
            .layout
            .ids
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect::<Vec<_>>();
        let (events, received) = mpsc::sync_channel(32);
        let qa = crate::history_device::HistoryQa {
            manifest,
            observation: crate::observation::Observation::injected(events),
            launch_id: "test".into(),
        };
        let mut active =
            Active::attach_fixed(&backend, &mut workspace, Size::new(120, 40)?, None, Some(120))?;
        for id in &ids {
            host.history().print(id, 1000);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while active
            .screens
            .iter()
            .any(|screen| screen.scroll.is_none_or(|p| p.history != 960))
        {
            for (terminal, screen) in active.terminals.iter_mut().zip(&mut active.screens) {
                for update in terminal.next(Duration::from_millis(5))? {
                    screen.apply(update);
                }
            }
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation("fixture timeout"));
            }
        }
        let mut accounting = Accounting::default();
        accounting.feed(false, b"{}\n");
        accounting.feed(true, b"{}\n");
        for ((request, channel), id) in [(1, 7), (2, 8)].into_iter().zip(&ids) {
            let attach = serde_json::json!({"id":request,"method":"terminal.attach","params":{"terminal":id,"cols":120,"rows":40,"history":10000}});
            let answer = serde_json::json!({"id":request,"result":{"channel":channel,"terminal":{"address":id}}});
            for (inbound, value) in [(false, attach), (true, answer)] {
                let frame = encode(0, Kind::Data, value.to_string().as_bytes())
                    .map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
                accounting.feed(inbound, &frame);
            }
        }
        register(
            Arc::new(Mutex::new(accounting)),
            Arc::new(AtomicBool::new(false)),
        )?;
        let mut driver = super::super::GateDriver::new(super::super::GateProgress::new(
            "target".into(),
            "parking".into(),
            2,
        )?);
        driver.progress.start_scan()?;
        driver.baseline = Some(vec![(1, 0), (2, 0)]);
        active.start_census(0, 1000, 960)?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut most = 0;
        while !driver.progress.in_interval() {
            let before = pass_timing::census_reads();
            driver.poll(&mut active, &qa, 7, 1, Some(40))?;
            most = most.max(pass_timing::census_reads() - before);
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation("census timeout"));
            }
        }
        let censuses = received
            .try_iter()
            .filter(|event| event["kind"] == "pane-census")
            .count();
        assert_eq!(censuses, 2, "both panes' censuses were recorded");
        assert_eq!(most, 16, "the most census pages one pass read");
        Ok(())
    })
    .join()
    .map_err(|_| crate::Error::HistoryObservation("driver test panicked"))?
}
