//! herdr-app #8 on Herdr 1: the reader's surfaces, and the poll that ends a
//! hold no further surface ends.
use super::{cursor_hold::HOLD, *};
use crate::{link::Link, mock_peer};
use sheprd_client::protocol::{
    CursorState, PaneSurfacePane, PaneSurfaceScrollMetrics, SurfaceRect,
};
use std::time::{Duration, Instant};

fn surface(revision: u64, x: u16, visible: bool) -> Arc<PaneSurfaceFrame> {
    let mut surface = mock_peer::surface(7);
    surface.surface_revision = revision;
    surface.frame.cursor = Some(CursorState {
        x,
        y: 3,
        visible,
        shape: 2,
    });
    Arc::new(surface)
}

fn live() -> Live {
    let snapshot: ClientShellSnapshot =
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    let mut live = Live::default();
    live.apply(ClientEvent::Snapshot(Arc::new(ClientShellSnapshot {
        revision: 7,
        ..snapshot
    })));
    live
}

/// The cursor column drawn, or `None` while the cursor is hidden.
fn column(live: &Live) -> Option<u16> {
    let cursor = live.surface.as_ref()?.frame.cursor.as_ref()?;
    cursor.visible.then_some(cursor.x)
}

#[test]
fn issue_8_a_cursor_hidden_for_one_surface_never_blinks() {
    let mut live = live();
    let start = Instant::now();
    live.show_surface(surface(1, 0, true), start);
    for frame in 0..40_u64 {
        let at = start + Duration::from_millis(33) * frame as u32;
        let x = frame as u16;
        live.show_surface(surface(2 * frame + 2, x + 9, false), at);
        // Where it was drawn, not where the redraw left it.
        assert_eq!(column(&live), Some(x), "frame {frame}");
        // The IME's candidates open where the cursor is drawn.
        let origin = gpui::Point::default();
        let ime = crate::terminal::input_cursor_bounds(live.surface.as_deref(), origin, 10., 20.);
        assert_eq!(ime.origin.x, gpui::px(f32::from(x) * 10.));
        let drawn = live.surface.as_ref().map(|s| s.surface_revision);
        assert_eq!(drawn, Some(2 * frame + 2), "the cells are the new ones");
        assert!(!live.hide_held_cursor(at + Duration::from_millis(8)));
        let at = at + Duration::from_millis(8);
        live.show_surface(surface(2 * frame + 3, x + 1, true), at);
        assert_eq!(column(&live), Some(x + 1), "frame {frame}");
    }

    // Hidden for good, by one surface or by several.
    let at = start + Duration::from_secs(2);
    live.show_surface(surface(100, 1, false), at);
    assert!(!live.hide_held_cursor(at + HOLD - Duration::from_millis(1)));
    assert!(live.hide_held_cursor(at + HOLD));
    assert_eq!(column(&live), None);
    assert!(!live.hide_held_cursor(at + HOLD * 2), "changes once");
    live.show_surface(surface(101, 1, false), at + HOLD * 2);
    assert_eq!(column(&live), None, "it was hidden already");

    live.show_surface(surface(102, 5, true), at + HOLD * 3);
    for step in 0..=8 {
        let at = at + HOLD * 3 + Duration::from_millis(10) * step;
        live.show_surface(surface(103 + u64::from(step), 1, false), at);
        assert_eq!(column(&live).is_some(), step < 8, "after {step} surfaces");
    }
}

#[test]
fn issue_8_a_held_cursor_goes_with_its_pane_and_its_surface() {
    let now = Instant::now();
    // Another pane has the focus: its cursor was never at that place.
    let mut live = live();
    let focused = |mut surface: Arc<PaneSurfaceFrame>, pane_id: &str| {
        let rect = SurfaceRect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        Arc::make_mut(&mut surface).panes = vec![PaneSurfacePane {
            pane_id: pane_id.into(),
            content_revision: 1,
            rect,
            inner_rect: rect,
            scrollbar_rect: None,
            scroll: None,
            focused: true,
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            alternate_screen_active: false,
            pixel_width: 0,
            pixel_height: 0,
        }];
        surface
    };
    live.show_surface(focused(surface(1, 4, true), "one"), now);
    live.show_surface(focused(surface(2, 1, false), "one"), now);
    assert_eq!(column(&live), Some(4));
    live.show_surface(focused(surface(2, 1, false), "two"), now);
    assert_eq!(column(&live), None);

    // The same pane scrolled back shows other rows there.
    live.show_surface(focused(surface(3, 4, true), "one"), now);
    let mut scrolled = focused(surface(4, 1, false), "one");
    Arc::make_mut(&mut scrolled).panes[0].scroll = Some(PaneSurfaceScrollMetrics {
        offset_from_bottom: 3,
        max_offset_from_bottom: 9,
        viewport_rows: 24,
    });
    live.show_surface(scrolled, now);
    assert_eq!(column(&live), None);

    // A surface dropped meanwhile does not come back with the hold's end.
    live.show_surface(surface(3, 4, true), now);
    live.show_surface(surface(4, 1, false), now);
    assert_eq!(column(&live), Some(4));
    live.surface = None;
    assert!(!live.hide_held_cursor(now + HOLD));
    assert!(live.surface.is_none());
}

/// Nothing else arrives after the cursor was hidden: polling hides it.
#[test]
fn issue_8_the_ui_poll_ends_the_hold() {
    let mut link = Link::default();
    link.reset();
    let update = |surface| {
        let mut inbox = link.inbox.lock().unwrap_or_else(|e| panic!("inbox: {e}"));
        inbox.apply(ClientEvent::Surface(surface));
    };
    {
        let mut inbox = link.inbox.lock().unwrap_or_else(|e| panic!("inbox: {e}"));
        let snapshot = live().snapshot;
        inbox.apply(ClientEvent::Snapshot(
            snapshot.unwrap_or_else(|| panic!("snapshot")),
        ));
    }
    update(surface(1, 4, true));
    let hidden = Instant::now();
    update(surface(2, 4, false));
    let deadline = hidden + Duration::from_secs(20);
    loop {
        if let Some(live) = link.take_update()
            && column(&live).is_none()
        {
            break;
        }
        assert!(Instant::now() < deadline, "the cursor stayed");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(hidden.elapsed() >= HOLD, "hidden at once");
    assert!(link.take_update().is_none(), "one redraw, not one per poll");
}
