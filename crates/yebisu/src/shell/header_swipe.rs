//! The header swipe (docs/parity.md): a finger or two on a trackpad across the
//! tab row, or across the compact top bar, goes to the next pane of the tab
//! (left) or to the one before (right), as the pager's dots do.
//!
//! The layer lies behind the header's buttons, so a tap and a long press on
//! them stay theirs. A tab strip with more tabs than room keeps the swipes
//! that start on it, to scroll.
use super::{
    single_pane::compact::Pager,
    swipe::{READS, coast_stop, step_from},
};
use crate::app::Smoke;
use gpui::{
    Context, DispatchPhase, HitboxBehavior, IntoElement, Pixels, Point, ScrollEvent, ScrollHandle,
    canvas, div, prelude::*, px,
};
use yebisu_parity::gesture::{PageSwipe, Phase};

/// The header swipe under way.
#[derive(Debug, Default)]
pub(crate) struct HeaderSwipe {
    swipe: PageSwipe,
    /// The tab as it was when the swipe began. Another one at the lift (the
    /// host moved the focus, a reconnect) makes the swipe do nothing.
    shown: Option<Pager>,
    /// The tab strip's scroll, kept from frame to frame.
    pub(in crate::shell) strip: ScrollHandle,
}

/// Whether a swipe that starts at `at` scrolls the tab strip.
fn strip_scrolls(strip: &ScrollHandle, at: Point<Pixels>) -> bool {
    strip.max_offset().x > px(0.) && strip.bounds().contains(&at)
}

impl Smoke {
    /// Takes the swipes over the element that it is put in, which must be
    /// `relative`; put it before (behind) the element's buttons. `strip` is the
    /// tab strip among them, if one is drawn.
    pub(in crate::shell) fn header_swipe_layer(
        &self,
        strip: Option<ScrollHandle>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let entity = cx.entity().downgrade();
        div()
            .absolute()
            .inset_0()
            .child(coast_stop("shell-header-coast"))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox, window, _| {
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            // Before anything can take the event: a gesture
                            // that starts elsewhere ends the one here, so a
                            // coast from the terminal never turns the pane.
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            let over = hitbox.should_handle_scroll(window)
                                && !strip
                                    .as_ref()
                                    .is_some_and(|strip| strip_scrolls(strip, event.position));
                            let _ = entity.update(cx, |this, cx| {
                                this.header_swipe(event, over, cx);
                            });
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    fn header_swipe(&mut self, event: &ScrollEvent, over: bool, cx: &mut Context<Self>) {
        let step = step_from(event, self.shell.swipe.clock.now());
        if step.phase == Phase::Started {
            self.shell.swipe.header.swipe.reset();
            self.shell.swipe.header.shown = over.then(|| self.header_pager()).flatten();
        }
        let header = &mut self.shell.swipe.header;
        let Some(shown) = header.shown.as_ref().filter(|_| over) else {
            return;
        };
        let Some(turn) = header.swipe.step(shown.count(), READS, step) else {
            return;
        };
        let shown = header.shown.take();
        if let Some(shown) = shown.filter(|shown| self.header_pager().as_ref() == Some(shown)) {
            self.turn_header_page(&shown, turn, cx);
        }
    }

    /// The panes that a header swipe goes through; `None` while it must do
    /// nothing: text is being composed (a turn would drop it), a pane change
    /// is on its way, lines are being moved, or a question, a field, Find
    /// (which searches one pane), a sheet or a popup is open.
    fn header_pager(&self) -> Option<Pager> {
        let busy = self.terminal.input.composition.marked.is_some()
            || self.terminal.navigating.is_some()
            || self.shell.panes.resize.is_some()
            || self.shell.panes.close.is_some()
            || self.find.is_some()
            || self.native_field_open()
            || self.new_space_open();
        if busy { None } else { self.pager() }
    }
}

#[cfg(test)]
#[path = "header_swipe_tests.rs"]
mod tests;
