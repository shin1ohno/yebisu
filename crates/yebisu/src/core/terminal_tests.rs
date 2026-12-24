//! One attached terminal: the modes it reports are those of the screen it
//! hands out, and it names every moment it must be looked at without bytes.
use super::super::fake_core::{FakeCore, NEVER, SOON};
use super::{CoreTerminal, FIRST_PAINT_TIMEOUT, Modes, SYNC_TIMEOUT, history_rows};
use crate::core::Backend;
use sheprd_backend::{ClientPaneInputEvent, Size, SurfaceUpdate, Terminal as _, TerminalId};
use sheprd_core_client::{Error, Method, frame::Kind};
use std::time::{Duration, Instant};

fn attached(policy: (usize, u32)) -> (Backend, FakeCore, CoreTerminal) {
    let (backend, core) = FakeCore::layered(NEVER, policy, |stream| stream);
    let id = TerminalId::new("t1").unwrap_or_else(|e| panic!("id: {e}"));
    let size = Size::new(20, 4).unwrap_or_else(|e| panic!("size: {e}"));
    let terminal = backend.attach(&id, size).unwrap_or_else(|e| panic!("{e}"));
    (backend, core, terminal)
}

/// The text of the rows that came after `core` sent `bytes`.
fn shown(core: &FakeCore, terminal: &mut CoreTerminal, bytes: &[u8]) -> String {
    core.send(core.channel(), Kind::Data, bytes);
    let updates = terminal.next(SOON).unwrap_or_else(|e| panic!("{e}"));
    text(&updates)
}

fn text(updates: &[SurfaceUpdate]) -> String {
    let mut text = String::new();
    for update in updates {
        let cells = match update {
            SurfaceUpdate::Frame(frame) => &frame.cells,
            SurfaceUpdate::Rows { rows, .. } => {
                for row in rows {
                    text.extend(row.cells.iter().map(|cell| cell.symbol.as_str()));
                }
                continue;
            }
            _ => continue,
        };
        text.extend(cells.iter().map(|cell| cell.symbol.as_str()));
    }
    text.trim_end().to_owned()
}

fn modes(bracketed_paste: bool, alternate_screen: bool) -> Option<Modes> {
    Some(Modes {
        bracketed_paste,
        alternate_screen,
    })
}

#[test]
fn the_modes_are_unknown_until_the_first_paint_and_follow_the_screen() {
    let (_backend, core, mut terminal) = attached((1000, 0));
    assert_eq!(terminal.modes(), None);
    let _ = terminal.next(Duration::ZERO);
    assert_eq!(terminal.modes(), None, "an empty read paints nothing");
    let screen = shown(&core, &mut terminal, b"\x1b[?2004h$ ");
    assert_eq!(screen, "$");
    assert_eq!(terminal.modes(), modes(true, false));
    // `read -s`: the prompt stops echoing and draws nothing new.
    let screen = shown(&core, &mut terminal, b"\x1b[?2004l");
    assert_eq!(screen, "$");
    assert_eq!(terminal.modes(), modes(false, false));
    let _ = shown(&core, &mut terminal, b"\x1b[?1049h\x1b[?2004h");
    assert_eq!(terminal.modes(), modes(true, true));
}

/// Cells and modes a program changes inside a synchronized update wait for
/// its end together; one that never ends is shown by the clock.
#[test]
fn a_held_update_hides_its_modes_and_names_its_release() {
    let (_backend, core, mut terminal) = attached((1000, 0));
    let _ = shown(&core, &mut terminal, b"\x1b[?2004hold");
    assert_eq!(terminal.deadline(), None);
    let screen = shown(&core, &mut terminal, b"\x1b[?2026h\r\x1b[?2004lnew");
    assert_eq!(screen, "old");
    assert_eq!(terminal.modes(), modes(true, false), "shown with `old`");
    let deadline = terminal.deadline().unwrap_or_else(|| panic!("no deadline"));
    assert!(deadline <= Instant::now() + SYNC_TIMEOUT);
    let updates = terminal.next(NEVER).unwrap_or_else(|e| panic!("{e}"));
    assert!(Instant::now() >= deadline, "released early");
    assert_eq!(text(&updates), "new");
    assert_eq!(terminal.modes(), modes(false, false));
    assert_eq!(terminal.deadline(), None);
}

/// Without a first paint the terminal is attached once more, without
/// history, and then given up.
#[test]
fn a_first_paint_that_never_comes_is_asked_for_once_more() {
    let (_backend, core, mut terminal) = attached((1000, 500));
    let asked = core.request(Method::TerminalAttach);
    assert_eq!(asked["params"]["history"], 500);
    let first = core.channel();
    let deadline = terminal.deadline().unwrap_or_else(|| panic!("no deadline"));
    assert!(deadline <= Instant::now() + FIRST_PAINT_TIMEOUT);
    terminal.expire_first_paint();
    assert!(terminal.next(Duration::ZERO).is_ok_and(|u| u.is_empty()));
    let (_, closed) = core.stream(Kind::Close);
    assert_eq!(closed.channel, first, "the old attachment goes first");
    let asked = core.request(Method::TerminalAttach);
    assert!(asked["params"]["history"].is_null(), "{asked}");
    assert!(core.channel() > first && terminal.deadline().is_some());
    terminal.expire_first_paint();
    for _ in 0..2 {
        assert!(matches!(
            terminal.next(Duration::ZERO),
            Err(Error::FirstPaintTimeout)
        ));
    }
    assert_eq!(terminal.deadline(), None);
}

#[test]
fn an_ended_terminal_has_nothing_to_wait_for() {
    let (_backend, core, mut terminal) = attached((1000, 500));
    core.send(core.channel(), Kind::Data, b"\x1b[?2026hbye");
    core.send(core.channel(), Kind::Close, br#"{"exit_code":3}"#);
    let started = Instant::now();
    loop {
        let updates = terminal.next(SOON).unwrap_or_else(|e| panic!("{e}"));
        if updates
            .iter()
            .any(|u| matches!(u, SurfaceUpdate::Ended(exit) if exit.code == Some(3)))
        {
            break;
        }
        assert!(started.elapsed() < SOON);
    }
    assert_eq!(terminal.deadline(), None);
    assert!(terminal.next(NEVER).is_ok_and(|updates| updates.is_empty()));
}

#[test]
fn keys_are_encoded_for_the_modes_in_effect() {
    let (_backend, core, mut terminal) = attached((1000, 0));
    let paste = ClientPaneInputEvent::Paste("a".into());
    for (bytes, sent) in [
        (&b"\x1b[?2004h"[..], &b"\x1b[200~a\x1b[201~"[..]),
        (b"\x1b[?2004l", b"a"),
    ] {
        let _ = shown(&core, &mut terminal, bytes);
        assert!(terminal.input(&paste).is_ok());
        assert_eq!(core.stream(Kind::Data).1.payload, sent);
    }
}

#[test]
fn history_stays_within_both_sides() {
    assert_eq!(history_rows(10_000, 50_000, 80), 10_000);
    assert_eq!(history_rows(10_000, 50_000, 201), 9_950);
    assert_eq!(history_rows(10_000, 300, 80), 300);
    assert_eq!(history_rows(0, 50_000, 80), 0);
}
