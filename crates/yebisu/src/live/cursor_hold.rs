//! A cursor that is hidden for a moment stays where it was.
//!
//! Programs hide the cursor, redraw and show it again. When the last part
//! arrives in a read of its own, the frame between has no cursor, and it
//! blinks as long as an agent works (herdr-app #8). So a hidden cursor counts
//! only once it has stayed hidden for `HOLD`. The held cursor is part of the
//! frame handed to the view: the IME's candidates stay where it is drawn.
use super::Live;
use sheprd_client::protocol::{CursorState, FrameData, PaneSurfaceFrame};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) const HOLD: Duration = Duration::from_millis(80);

fn visible(cursor: Option<&CursorState>) -> bool {
    cursor.is_some_and(|cursor| cursor.visible)
}

/// Since when a cursor that would now replace the drawn one is hidden, if the
/// drawn one is to stay. `since` is that time when it stayed before.
fn held_since(
    drawn: Option<&CursorState>,
    next: Option<&CursorState>,
    since: Option<Instant>,
    now: Instant,
) -> Option<Instant> {
    // No cursor at all is one scrolled out of view: there is no place for it.
    let hides = visible(drawn) && next.is_some_and(|next| !next.visible);
    let since = since.unwrap_or(now);
    (hides && now.saturating_duration_since(since) < HOLD).then_some(since)
}

/// The hold of one Herdr 2 pane, whose frame the worker owns.
#[derive(Default)]
pub(crate) struct CursorHold(Option<(CursorState, Instant)>);

impl CursorHold {
    /// The cursor to draw now that the program's is `next`.
    pub(crate) fn next(
        &mut self,
        drawn: Option<CursorState>,
        next: Option<CursorState>,
        now: Instant,
    ) -> Option<CursorState> {
        let since = self.0.take().map(|(_, since)| since);
        match (held_since(drawn.as_ref(), next.as_ref(), since, now), next) {
            (Some(since), Some(hidden)) => {
                self.0 = Some((hidden, since));
                drawn
            }
            (_, next) => next,
        }
    }

    /// The program's cursor, once it has been hidden for long enough.
    pub(crate) fn expired(&mut self, now: Instant) -> Option<CursorState> {
        self.0
            .take_if(|(_, since)| now.saturating_duration_since(*since) >= HOLD)
            .map(|(hidden, _)| hidden)
    }
}

/// A Herdr 1 surface drawn with the cursor of the one before it.
#[derive(Clone)]
pub(super) struct HeldSurface {
    drawn: Arc<PaneSurfaceFrame>,
    /// The surface as the daemon sent it.
    sent: Arc<PaneSurfaceFrame>,
    since: Instant,
}

/// The frame that has the cursor: an open popup's, else the grid's.
fn input_frame(surface: &PaneSurfaceFrame) -> &FrameData {
    surface
        .popup
        .as_ref()
        .map_or(&surface.frame, |popup| &popup.frame)
}

/// Whether both cursors belong to the same terminal in the same place.
fn same_place(old: &PaneSurfaceFrame, new: &PaneSurfaceFrame) -> bool {
    let sides = |surface| {
        let frame: &FrameData = input_frame(surface);
        (frame.width, frame.height)
    };
    let popup = |surface: &PaneSurfaceFrame| {
        let popup = surface.popup.as_ref()?;
        Some(popup.terminal_id.clone())
    };
    let pane = |surface: &PaneSurfaceFrame| {
        let pane = surface.panes.iter().find(|pane| pane.focused)?;
        let back = pane.scroll.map_or(0, |scroll| scroll.offset_from_bottom);
        Some((pane.pane_id.clone(), pane.inner_rect, back))
    };
    old.boot_id == new.boot_id
        && sides(old) == sides(new)
        && popup(old) == popup(new)
        && pane(old) == pane(new)
}

impl Live {
    /// Makes `sent` the surface to draw, with the cursor drawn last while
    /// its own has only just been hidden. Runs on the reader's thread.
    pub(super) fn show_surface(&mut self, sent: Arc<PaneSurfaceFrame>, now: Instant) {
        let held = self.held_surface.take();
        let since = self.surface.as_ref().and_then(|old| {
            let since = held
                .filter(|held| Arc::ptr_eq(&held.drawn, old))
                .map(|held| held.since);
            let (drawn, next) = (&input_frame(old).cursor, &input_frame(&sent).cursor);
            let since = held_since(drawn.as_ref(), next.as_ref(), since, now)?;
            same_place(old, &sent).then(|| (since, drawn.clone()))
        });
        let Some((since, cursor)) = since else {
            self.surface = Some(sent);
            return;
        };
        let mut drawn = (*sent).clone();
        match &mut drawn.popup {
            Some(popup) => popup.frame.cursor = cursor,
            None => drawn.frame.cursor = cursor,
        }
        let drawn = Arc::new(drawn);
        self.surface = Some(drawn.clone());
        self.held_surface = Some(HeldSurface { drawn, sent, since });
    }

    /// Shows the surface as sent once its cursor has been hidden for long
    /// enough; true when that changed what is drawn.
    pub(crate) fn hide_held_cursor(&mut self, now: Instant) -> bool {
        let due = |held: &mut HeldSurface| now.saturating_duration_since(held.since) >= HOLD;
        let Some(held) = self.held_surface.take_if(due) else {
            return false;
        };
        // A surface dropped or replaced since is not brought back.
        let drawn = |surface: &Arc<PaneSurfaceFrame>| Arc::ptr_eq(surface, &held.drawn);
        if !self.surface.as_ref().is_some_and(drawn) {
            return false;
        }
        self.surface = Some(held.sent);
        true
    }
}
