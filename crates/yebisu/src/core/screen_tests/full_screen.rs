//! herdr-app #1878: a row a full-screen program draws once must stay on the
//! frame while the rest of the screen changes. The pinned emulator reads the
//! program's bytes and `publish_for` composes them.
use super::support::{saved, size};
use crate::core::screen::{Screen, publish_for};
use sheprd_backend::SurfaceUpdate;
use sheprd_client::protocol::PaneSurfaceFrame;
use sheprd_terminal::Damage;

/// OpenCode 2 (`@opencode-ai/cli` 0.0.0-beta-19271) in a 100x30 pty with
/// `TERM=xterm-256color`: "First", its reply, `/new`, "Second", its reply,
/// answered by a local stand-in for the model. Recorded 2026-12-24.
const OPENCODE: &[u8] = include_bytes!("../../../fixtures/terminal/opencode2-two-sessions.bin");

/// Row `y` of the frame, without its trailing blanks.
fn row(surface: &PaneSurfaceFrame, y: usize) -> String {
    let width = usize::from(surface.frame.width);
    let cells = surface.frame.cells[y * width..(y + 1) * width].iter();
    let cells = cells.filter(|cell| !cell.skip);
    let text = cells.map(|cell| cell.symbol.as_str()).collect::<String>();
    text.trim_end().to_owned()
}

/// `chunks` fed in order to one 100x30 pane, composed as the view draws it.
fn composed<'a>(chunks: impl Iterator<Item = &'a [u8]>) -> crate::Result<PaneSurfaceFrame> {
    let mut emulator = sheprd_terminal::Emulator::new(size(100, 30)?, 1000);
    let mut screen = Screen::default();
    for chunk in chunks {
        emulator.feed(chunk);
        // As the worker gets them: a whole frame, then only the rows that
        // changed, so a row drawn once must outlive every later patch.
        match emulator.take_damage() {
            Damage::Full(frame) => screen.apply(SurfaceUpdate::Frame(frame)),
            Damage::Rows { rows, cursor } => screen.apply(SurfaceUpdate::Rows { cursor, rows }),
        };
    }
    let one = [screen];
    let live = publish_for(&one, &saved(0, false)?, size(100, 30)?, (1, 1, 0), None);
    let Some(surface) = live.surface.as_deref() else {
        panic!("published a surface");
    };
    Ok(surface.clone())
}

#[test]
fn issue_1878_a_tab_row_above_a_scroll_region_stays() -> crate::Result<()> {
    let mut bytes = String::from("\x1b[?1049h\x1b[?2026h\x1b[1;1H1 First  2 Second\x1b[2;30r");
    bytes.push_str("\x1b[30;1H");
    for line in 0..40 {
        bytes.push_str(&format!("\r\nline {line}"));
    }
    bytes.push_str("\x1b[?2026l");
    // Then one line at a time, which reach the view as changed rows only.
    let more = (40..45).map(|line| format!("\r\nline {line}"));
    let chunks = std::iter::once(bytes).chain(more).collect::<Vec<_>>();
    let surface = composed(chunks.iter().map(String::as_bytes))?;
    assert_eq!(row(&surface, 0), "1 First  2 Second");
    assert_eq!(row(&surface, 1), "line 16");
    assert_eq!(row(&surface, 29), "line 44");
    Ok(())
}

#[test]
fn issue_1878_opencode_shows_the_tabs_of_both_sessions() -> crate::Result<()> {
    // As one read, and cut at every place an SSH channel might cut it.
    for step in [OPENCODE.len(), 4096, 7] {
        let surface = composed(OPENCODE.chunks(step))?;
        let tabs = row(&surface, 0);
        let names = tabs.split_whitespace().collect::<Vec<_>>();
        assert_eq!(
            names,
            ["First", "reply", "Second", "reply", "+"],
            "by {step} bytes"
        );
        assert!(row(&surface, 3).contains("Second"), "the second session");
    }
    Ok(())
}
