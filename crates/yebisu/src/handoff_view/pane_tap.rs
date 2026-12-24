//! A tap on a pane of a split moves the focus to it, so that what is typed
//! next goes to the pane that was tapped (issue 7). Only a tap does: a press
//! that turns into a drag selects, Select mode and a second click select, and
//! a pan scrolls. The program in the pane is told nothing of the tap, whether
//! or not it reads the mouse.
use crate::app::Smoke;
use gpui::{Context, Pixels, Point, Window, px};

/// A pane's name sits on its border, half of its 20 pt above it.
const NAME_ABOVE: f32 = 10.;

impl Smoke {
    /// Focuses the pane drawn at `at`, its padding and its name included.
    pub(super) fn focus_pane_at(
        &mut self,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.pane_where(|geometry, surface| {
            let panes = geometry.framed_panes(surface);
            let within = |reach| {
                panes
                    .iter()
                    .find(|placement| placement.outline.dilate(px(reach)).contains(&at))
            };
            within(0.)
                .or_else(|| within(NAME_ABOVE))
                .map(|placement| placement.pane.pane_id.clone())
        });
        if pane.is_some_and(|id| self.focus_drawn_pane(&id, cx)) {
            window.request_virtual_keyboard();
        }
    }

    /// Focuses the pane that a cell of the frame belongs to; true when the
    /// focus moves.
    pub(super) fn focus_pane_of(&mut self, (x, y): (u16, u16), cx: &mut Context<Self>) -> bool {
        let pane = self.pane_where(|_, surface| {
            surface
                .panes
                .iter()
                .find(|pane| crate::terminal::in_rect(pane.inner_rect, x, y))
                .map(|pane| pane.pane_id.clone())
        });
        pane.is_some_and(|id| self.focus_drawn_pane(&id, cx))
    }

    /// The pane that `find` picks from what is drawn now; none under a popup,
    /// which has the keys.
    fn pane_where(
        &self,
        find: impl FnOnce(
            &crate::input_geometry::InputGeometry,
            &sheprd_client::protocol::PaneSurfaceFrame,
        ) -> Option<String>,
    ) -> Option<String> {
        let (_, surface) = self.terminal.coherent_frame()?;
        if surface.popup.is_some() || surface.panes.len() < 2 {
            return None;
        }
        find(&self.terminal.geometry, &surface)
    }
}

#[cfg(test)]
#[path = "pane_tap_tests.rs"]
mod tests;
