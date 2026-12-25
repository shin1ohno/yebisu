//! What yebisu says of a program that ended.
use super::support::{saved, screen, size};
use crate::core::{screen::failures, screen::publish, store::Saved};
use sheprd_backend::{Exit, SurfaceUpdate, TerminalId};

/// A failed run does not look like a clean one (herdr-app issue 1981).
#[test]
fn issue_1981_the_status_names_the_exit_code() -> crate::Result<()> {
    let layout = Saved {
        ids: vec![TerminalId::new("t1")?],
        ..Saved::default()
    };
    for (code, said) in [
        (Some(3), "ended: 1 (exit code 3)"),
        (Some(0), "ended: 1 (finished)"),
        (None, "ended: 1 (stopped)"),
    ] {
        let mut screens = [screen("a", 90, 26)];
        screens[0].apply(SurfaceUpdate::Ended(Exit { code }));
        let live = publish(&screens, &layout, size(90, 26)?, 1, 1, 1, None);
        assert!(live.status.ends_with(said), "{}", live.status);
        assert!(live.connected);
        assert_eq!(
            failures(&screens, |_| true),
            None,
            "its screen stays and says it"
        );
    }
    Ok(())
}

/// In a split the ended pane closes, so only a notice can tell.
#[test]
fn issue_1981_a_pane_that_closes_after_a_failure_says_so() -> crate::Result<()> {
    let end = |code| {
        let mut screens = [screen("a", 90, 26), screen("b", 90, 26)];
        screens[1].apply(SurfaceUpdate::Ended(Exit { code }));
        failures(&screens, |_| true)
    };
    assert_eq!(end(Some(3)).as_deref(), Some("Pane 2 closed: exit code 3"));
    assert_eq!(end(Some(0)), None);
    assert_eq!(end(None), None);
    let running = publish(
        &[screen("a", 90, 26), screen("b", 90, 26)],
        &saved(0, false)?,
        size(90, 26)?,
        1,
        1,
        1,
        None,
    );
    assert!(!running.status.contains("ended"));
    Ok(())
}

/// Two panes that end in one pass: one closes, the last keeps its screen,
/// and its status says how it ended.
#[test]
fn a_notice_names_only_the_panes_that_close() {
    let end = |codes: [Option<i32>; 2]| {
        let mut screens = [screen("a", 90, 26), screen("b", 90, 26)];
        for (screen, code) in screens.iter_mut().zip(codes) {
            screen.apply(SurfaceUpdate::Ended(Exit { code }));
        }
        failures(&screens, |_| true)
    };
    let first = "Pane 1 closed: exit code 1";
    assert_eq!(end([Some(1), Some(2)]).as_deref(), Some(first));
    assert_eq!(end([Some(0), Some(2)]), None);
}
