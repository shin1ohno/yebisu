//! The census deadline measures stalls: it restarts on every accepted page.
use super::{PagedCensus, ScanPhase};
use crate::core::screen::Screen;
use crate::core_mock::Host;
use sheprd_backend::{Backend as _, Role, Size, Terminal as _, TerminalId};
use sheprd_core_client::{CoreBackend, CoreTerminal};
use std::time::{Duration, Instant};

/// The mock host and its backend must outlive the attached terminal.
/// Fields drop in order, so the terminal goes before its backend and host.
struct Fixture {
    terminal: CoreTerminal,
    visible: Screen,
    _backend: CoreBackend,
    _host: Host,
}

/// A 1,000-row fixture pane at the live bottom with 960 history rows.
fn fixture() -> crate::Result<Fixture> {
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let mut terminal =
        backend.attach(&TerminalId::new("t1")?, Size::new(120, 40)?, Role::Active)?;
    host.history().print("t1", 1_000);
    let mut visible = Screen::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while visible.scroll.is_none_or(|p| p.history != 960) {
        for update in terminal.next(Duration::from_millis(5))? {
            visible.apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("fixture timeout"));
        }
    }
    Ok(Fixture {
        terminal,
        visible,
        _backend: backend,
        _host: host,
    })
}

#[test]
fn slow_but_progressing_census_outlives_its_stall_window() -> crate::Result<()> {
    let mut pane = fixture()?;
    let (terminal, visible) = (&mut pane.terminal, &pane.visible);
    let stall = Duration::from_secs(2);
    let gap = Duration::from_millis(200);
    let started = Instant::now();
    let mut scan = PagedCensus::start_within(terminal, visible, "t1", 1_000, 960, stall)?;
    let mut pages = 0_usize;
    let result = loop {
        let before = scan.expected_offset;
        let updates = terminal.next(Duration::from_millis(5))?;
        if let Some((restored, result)) = scan.advance(terminal, updates)? {
            assert_eq!(restored.scroll.map(|p| p.offset), Some(0));
            break result;
        }
        if matches!(scan.phase, ScanPhase::Pages) && scan.expected_offset != before {
            // Every page arrives well inside the window, but all of them
            // together take longer than one window.
            pages += 1;
            std::thread::sleep(gap);
        }
        if started.elapsed() >= Duration::from_secs(120) {
            return Err(crate::Error::HistoryObservation("slow census timeout"));
        }
    };
    assert_eq!(pages, 24, "960 history rows advance in 24 pages of 40");
    assert!(
        started.elapsed() > stall * 2,
        "census finished in {:?}, inside one stall window",
        started.elapsed()
    );
    assert_eq!(result.first, "t1:0000000");
    assert_eq!(result.last, "t1:0000999");
    assert_eq!(result.history_rows, 960);
    Ok(())
}

#[test]
fn census_that_stops_advancing_fails_one_window_after_its_last_page() -> crate::Result<()> {
    let mut pane = fixture()?;
    let (terminal, visible) = (&mut pane.terminal, &pane.visible);
    let stall = Duration::from_millis(300);
    let mut scan = PagedCensus::start_within(terminal, visible, "t1", 1_000, 960, stall)?;
    let bail = Instant::now() + Duration::from_secs(60);
    // Accept a few real pages first, so the stall follows observed progress.
    while scan.expected_offset > 960 - 3 * 40 {
        let updates = terminal.next(Duration::from_millis(5))?;
        if scan.advance(terminal, updates)?.is_some() {
            return Err(crate::Error::HistoryObservation("census ended early"));
        }
        if Instant::now() >= bail {
            return Err(crate::Error::HistoryObservation("progress timeout"));
        }
    }
    // The pane now delivers nothing: no damage, so no page can be accepted.
    let last_page = Instant::now();
    while !matches!(scan.phase, ScanPhase::Restore(Err("census timeout"))) {
        if scan.advance(terminal, Vec::new())?.is_some() {
            return Err(crate::Error::HistoryObservation("stalled census passed"));
        }
        if Instant::now() >= bail {
            return Err(crate::Error::HistoryObservation("stall was never detected"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let detected = last_page.elapsed();
    assert!(detected >= stall, "stall reported after {detected:?}");
    assert!(
        detected < Duration::from_secs(10),
        "stall took {detected:?} to report"
    );
    // Once the pane answers again, the scan restores the offset and fails.
    loop {
        let updates = terminal.next(Duration::from_millis(5))?;
        match scan.advance(terminal, updates) {
            Err(error) => {
                assert!(error.to_string().contains("census timeout"), "{error}");
                assert_eq!(scan.screen.scroll.map(|p| p.offset), Some(0));
                break;
            }
            Ok(Some(_)) => return Err(crate::Error::HistoryObservation("stalled census passed")),
            Ok(None) => (),
        }
        if Instant::now() >= bail {
            return Err(crate::Error::HistoryObservation("restore timeout"));
        }
    }
    Ok(())
}
