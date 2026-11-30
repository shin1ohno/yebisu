use super::{Census, fixture_spawns, fixture_workspace};
use sheprd_backend::{FrameData, ScrollPosition};
use sheprd_client::protocol::CellData;

fn frame(ordinals: &[usize]) -> FrameData {
    let mut cells = Vec::new();
    for ordinal in ordinals {
        let row = format!("t7:{ordinal:07}");
        for symbol in row.chars().chain(std::iter::repeat(' ')).take(20) {
            cells.push(CellData {
                symbol: symbol.to_string(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            });
        }
    }
    FrameData {
        width: 20,
        height: 3,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

fn scroll(offset: usize) -> ScrollPosition {
    ScrollPosition {
        history: 5,
        offset,
        rows: 3,
    }
}

#[test]
fn fixture_commands_are_owned_and_do_not_invent_terminal_ids() -> crate::Result<()> {
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000}"#,
    )?;
    let commands = fixture_spawns(&manifest)?;
    assert_eq!(commands.len(), 5);
    for (index, command) in commands.iter().enumerate() {
        assert_eq!(
            command.labels.get("yebisu.history.run").map(String::as_str),
            Some("run-1")
        );
        assert_eq!(
            command
                .labels
                .get("yebisu.history.role")
                .map(String::as_str),
            Some(if index == 4 { "parking" } else { "target" })
        );
        assert!(
            command
                .argv
                .contains(&format!("/owned/fixture-run-1-{index}.json"))
        );
        assert!(command.argv.contains(&"60000".to_owned()));
    }
    Ok(())
}

#[test]
fn fixture_workspace_uses_returned_ids_and_cleans_only_its_own() -> crate::Result<()> {
    let host = crate::core_mock::Host::default();
    host.history().enable(100_000);
    let (backend, _receipts) = host.recorded(false)?;
    let before = backend
        .core()
        .list(false)?
        .terminals
        .into_iter()
        .map(|terminal| terminal.address)
        .collect::<std::collections::BTreeSet<_>>();
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000}"#,
    )?;
    let (mut workspace, lease) = fixture_workspace(&backend, &manifest)?;
    assert_eq!(workspace.tabs.len(), 2);
    assert_eq!(workspace.tabs[0].layout.ids.len(), 4);
    assert_eq!(workspace.tabs[1].layout.ids.len(), 1);
    let owned = workspace
        .tabs
        .iter()
        .flat_map(|tab| tab.layout.ids.iter())
        .map(|id| id.as_str().to_owned())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(owned.len(), 5);
    assert!(owned.is_disjoint(&before));
    let active = super::super::worker::Active::attach_fixed(
        &backend,
        &mut workspace,
        sheprd_backend::Size::new(80, 40)?,
        None,
        Some(200),
    )?;
    for id in &workspace.tabs[0].layout.ids {
        let attaches = host.history().attaches(id.as_str());
        assert_eq!(attaches.len(), 1);
        assert_eq!((attaches[0].cols, attaches[0].rows), (200, 40));
    }
    drop(active);
    drop(lease);
    let after = backend
        .core()
        .list(false)?
        .terminals
        .into_iter()
        .map(|terminal| terminal.address)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(before, after);
    Ok(())
}

#[test]
fn physical_page_overlap_is_consumed_once() -> crate::Result<()> {
    let mut census = Census::new("t7", 20, 3, 5, 11)?;
    assert_eq!(census.page(&frame(&[3, 4, 5]), scroll(5))?, Some(3));
    assert_eq!(census.page(&frame(&[6, 7, 8]), scroll(2))?, Some(2));
    assert_eq!(census.page(&frame(&[8, 9, 10]), scroll(0))?, None);
    let result = census.finish()?;
    assert_eq!(result.first, "t7:0000003");
    assert_eq!(result.last, "t7:0000010");
    assert_eq!(result.history_rows, 5);
    assert_eq!(result.digest.len(), 64);
    Ok(())
}

#[test]
fn duplicate_gap_and_changed_geometry_fail() -> crate::Result<()> {
    for (bad, reason) in [
        ([5, 7, 8], "duplicate"),
        ([7, 8, 9], "missing or reordered"),
    ] {
        let mut census = Census::new("t7", 20, 3, 5, 11)?;
        census.page(&frame(&[3, 4, 5]), scroll(5))?;
        let result = census.page(&frame(&bad), scroll(2));
        assert!(result.is_err_and(|error| error.to_string().contains(reason)));
    }
    let mut census = Census::new("t7", 20, 3, 5, 11)?;
    let mut wrong = frame(&[3, 4, 5]);
    wrong.width = 19;
    assert!(census.page(&wrong, scroll(5)).is_err());
    assert!(census.finish().is_err());
    Ok(())
}

#[test]
fn census_reads_the_actual_attached_emulator() -> crate::Result<()> {
    use crate::core::screen::Screen;
    use crate::core_mock::Host;
    use sheprd_backend::{
        Backend as _, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, Role, Size,
        Terminal as _, TerminalId,
    };
    use std::time::{Duration, Instant};

    fn step(
        terminal: &mut sheprd_core_client::CoreTerminal,
        screen: &mut Screen,
    ) -> crate::Result<()> {
        for update in terminal.next(Duration::from_millis(5))? {
            screen.apply(update);
        }
        Ok(())
    }
    fn wait_at(
        terminal: &mut sheprd_core_client::CoreTerminal,
        screen: &mut Screen,
        offset: usize,
        first: usize,
    ) -> crate::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let expected = format!("t1:{first:07}");
        loop {
            step(terminal, screen)?;
            let top = screen.frame.as_ref().map(|frame| {
                frame
                    .cells
                    .iter()
                    .take(expected.len())
                    .map(|cell| cell.symbol.as_str())
                    .collect::<String>()
            });
            if screen.scroll.is_some_and(|scroll| scroll.offset == offset)
                && top.as_deref() == Some(&expected)
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation(
                    "private peer census timed out",
                ));
            }
        }
    }
    fn scroll(
        terminal: &mut sheprd_core_client::CoreTerminal,
        kind: ClientMouseKind,
        lines: u16,
    ) -> crate::Result<()> {
        terminal.input(&ClientPaneInputEvent::Mouse {
            kind,
            position: ClientMousePosition::Cell { column: 0, row: 0 },
            geometry: None,
            modifiers: 0,
            lines,
        })?;
        Ok(())
    }

    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _receipts) = host.recorded(false)?;
    let mut terminal =
        backend.attach(&TerminalId::new("t1")?, Size::new(120, 40)?, Role::Active)?;
    let mut screen = Screen::default();
    host.history().print("t1", 1_000);
    wait_at(&mut terminal, &mut screen, 0, 960)?;
    scroll(&mut terminal, ClientMouseKind::ScrollUp, u16::MAX)?;
    wait_at(&mut terminal, &mut screen, 960, 0)?;
    let mut census = Census::new("t1", 120, 40, 960, 1_000)?;
    loop {
        let frame = screen
            .frame
            .as_ref()
            .ok_or(crate::Error::HistoryObservation("missing frame"))?;
        let position = screen
            .scroll
            .ok_or(crate::Error::HistoryObservation("missing scroll"))?;
        let Some(step) = census.page(frame, position)? else {
            break;
        };
        scroll(&mut terminal, ClientMouseKind::ScrollDown, step)?;
        let next_offset = position.offset - usize::from(step);
        wait_at(&mut terminal, &mut screen, next_offset, 960 - next_offset)?;
    }
    let result = census.finish()?;
    assert_eq!(result.first, "t1:0000000");
    assert_eq!(result.last, "t1:0000999");
    Ok(())
}
