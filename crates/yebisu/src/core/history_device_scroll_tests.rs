//! Tests the real attached-screen observation adapter without a physical device.
use super::{fixture_spawns, fixture_workspace};
use crate::core::worker::Active;
use crate::core_mock::Host;
use sheprd_backend::{FrameData, ScrollPosition, Size};
use sheprd_client::protocol::CellData;
use std::sync::mpsc;

fn manifest() -> crate::Result<crate::history_device::Manifest> {
    crate::history_device::Manifest::parse(
        r#"{"run_id":"scroll-run","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":60000}"#,
    )
}

fn frame() -> FrameData {
    FrameData {
        width: 120,
        height: 40,
        cells: vec![
            CellData {
                symbol: " ".into(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            };
            120 * 40
        ],
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

#[test]
fn post_gate_scroll_changes_are_recorded_once_per_offset() -> crate::Result<()> {
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = manifest()?;
    let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
    let terminal = workspace.tabs[0].layout.ids[0].as_str().to_owned();
    let (sender, received) = mpsc::sync_channel(32);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "test".into(),
    };
    let mut active = Active::attach_fixed(
        &backend,
        &mut workspace,
        Size::new(120, 40)?,
        None,
        Some(120),
    )?;
    active.screens[0].frame = Some(frame());
    active.screens[0].scroll = Some(ScrollPosition {
        history: 100,
        offset: 0,
        rows: 40,
    });
    active.observe_history(&qa, "target", 7, 1, Some(40), true)?;
    assert_eq!(
        received
            .recv()
            .map_err(|_| crate::Error::HistoryObservation("test receipt missing"))?
            .get("kind")
            .and_then(|v| v.as_str()),
        Some("post-gate-visible")
    );
    for offset in [8, 8, 0] {
        active.screens[0].scroll = Some(ScrollPosition {
            history: 100,
            offset,
            rows: 40,
        });
        active.observe_history(&qa, "target", 7, 1, Some(40), true)?;
    }
    let events = received.try_iter().collect::<Vec<_>>();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["kind"], "post-gate-scroll");
    assert_eq!(events[0]["terminal_id"], terminal);
    assert_eq!(events[0]["offset"], 8);
    assert_eq!(events[1]["offset"], 0);
    Ok(())
}

#[test]
fn ordinary_attachment_emits_no_history_scroll_receipts() -> crate::Result<()> {
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = manifest()?;
    let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
    let (sender, received) = mpsc::sync_channel(32);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "test".into(),
    };
    let mut active =
        Active::attach_fixed(&backend, &mut workspace, Size::new(120, 40)?, None, None)?;
    active.screens[0].frame = Some(frame());
    active.screens[0].scroll = Some(ScrollPosition {
        history: 100,
        offset: 8,
        rows: 40,
    });
    active.observe_history(&qa, "target", 7, 1, Some(40), true)?;
    assert!(received.try_recv().is_err());
    Ok(())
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
        assert!(command.argv.contains(&"7200".to_owned()));
    }
    Ok(())
}
