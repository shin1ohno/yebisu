//! herdr-app #8: the cursor of a program that shows it again only after its
//! synchronized redraw (Codex under a console that splits the two).
use super::support::{saved, size};
use crate::{core::screen::Screen, live::cursor_hold::HOLD};
use sheprd_backend::SurfaceUpdate;
use sheprd_client::protocol::CursorState;
use sheprd_terminal::{Damage, Emulator};
use std::time::{Duration, Instant};

struct Pane {
    screen: Screen,
    emulator: Emulator,
}

impl Pane {
    /// True when the worker would publish for it.
    fn print(&mut self, bytes: &str, now: Instant) -> bool {
        self.emulator.feed(bytes.as_bytes());
        let update = match self.emulator.take_damage() {
            Damage::Full(frame) => SurfaceUpdate::Frame(frame),
            Damage::Rows { rows, cursor } => SurfaceUpdate::Rows { cursor, rows },
        };
        self.screen.apply_at(update, now)
    }

    /// The cursor of the surface published now.
    fn published(&self) -> crate::Result<Option<CursorState>> {
        let mut saved = saved(0, false)?;
        saved.ids.truncate(1);
        let screens = std::slice::from_ref(&self.screen);
        let live = crate::core::screen::publish(screens, &saved, size(10, 2)?, 1, 1, 1, None);
        Ok(live
            .surface
            .and_then(|surface| surface.frame.cursor.clone()))
    }
}

#[test]
fn issue_8_a_cursor_shown_after_the_redraw_never_blinks() -> crate::Result<()> {
    let mut pane = Pane {
        screen: Screen::default(),
        emulator: Emulator::new(size(10, 2)?, 0),
    };
    let start = Instant::now();
    pane.print("\x1b[2;3H", start);
    let shown = pane.published()?.filter(|cursor| cursor.visible);
    assert_eq!(shown.map(|cursor| (cursor.x, cursor.y)), Some((2, 1)));
    let mut hidden = 0;
    for frame in 0..40 {
        let at = start + Duration::from_millis(33) * frame;
        pane.print("\x1b[?2026h\x1b[?25l\x1b[1;1Hframe\x1b[?2026l", at);
        let drawn = pane.published()?;
        hidden += usize::from(!drawn.as_ref().is_some_and(|cursor| cursor.visible));
        // Not where the redraw left it either: that would jump.
        assert_eq!(drawn.map(|cursor| (cursor.x, cursor.y)), Some((2, 1)));
        let at = at + Duration::from_millis(8);
        assert!(!pane.screen.hide_held_cursor(at));
        pane.print("\x1b[2;3H\x1b[?25h", at);
        hidden += usize::from(!pane.published()?.is_some_and(|cursor| cursor.visible));
    }
    assert_eq!(hidden, 0, "of 80 frames");

    // A program that hides it for good gets that, without another byte.
    let at = start + Duration::from_secs(2);
    pane.print("\x1b[?25l", at);
    assert!(pane.screen.hide_held_cursor(at + HOLD));
    assert!(pane.published()?.is_some_and(|cursor| !cursor.visible));
    assert!(!pane.screen.hide_held_cursor(at + HOLD * 2));
    // A further redraw while hidden does not bring it back.
    pane.print("more", at + HOLD * 2);
    assert!(pane.published()?.is_some_and(|cursor| !cursor.visible));
    Ok(())
}

#[test]
fn issue_8_a_resized_frame_does_not_keep_the_old_cursor() -> crate::Result<()> {
    let mut pane = Pane {
        screen: Screen::default(),
        emulator: Emulator::new(size(10, 2)?, 0),
    };
    let now = Instant::now();
    pane.print("\x1b[2;9H", now);
    pane.emulator.resize(size(5, 2)?);
    pane.print("\x1b[?25l", now);
    let cursor = pane.screen.frame.and_then(|frame| frame.cursor);
    assert!(cursor.is_some_and(|cursor| !cursor.visible));
    Ok(())
}

/// Issue 604 beside #8: a repaint under a held cursor draws what is drawn
/// already, so it is no change; the cursor's end and a new cell are.
#[test]
fn issue_604_a_repaint_that_hides_the_cursor_for_a_moment_is_no_change() -> crate::Result<()> {
    let mut pane = Pane {
        screen: Screen::default(),
        emulator: Emulator::new(size(10, 2)?, 0),
    };
    let start = Instant::now();
    assert!(pane.print("idle\x1b[2;3H", start));
    // A whole frame, as after a clear, counts by what it draws as well.
    let whole = pane.screen.frame.clone();
    let mut whole = whole.unwrap_or_else(|| panic!("a frame"));
    let frame = |frame: &sheprd_backend::FrameData| SurfaceUpdate::Frame(frame.clone());
    assert!(
        !pane.screen.apply_at(frame(&whole), start),
        "the same frame"
    );
    whole.cells[9].symbol = "x".into();
    assert!(pane.screen.apply_at(frame(&whole), start), "another one");
    whole.cells[9].symbol = " ".into();
    assert!(pane.screen.apply_at(frame(&whole), start));
    for frame in 1..40 {
        let at = start + Duration::from_millis(33) * frame;
        assert!(!pane.print("\x1b[?25l\x1b[1;1Hidle", at), "hidden, {frame}");
        let at = at + Duration::from_millis(8);
        assert!(!pane.print("\x1b[2;3H\x1b[?25h", at), "back, {frame}");
    }
    let at = start + Duration::from_secs(2);
    assert!(pane.print("\x1b[1;1Hbusy\x1b[2;3H", at), "new cells");
    assert!(!pane.print("\x1b[?25l", at));
    assert!(
        pane.print("\x1b[?25l\x1b[1;1Hbusy", at + HOLD),
        "hidden for good"
    );
    Ok(())
}
