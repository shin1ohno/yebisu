//! One size for one gesture. A program draws its whole screen again for every
//! size its terminal takes, on the computer too, and a window edge, a rotation
//! or the keyboard passes through many sizes on its way (herdr-app #1293 and
//! #2140). While the window's own measurements change, the terminal keeps the
//! size it has and goes on drawing; the size it ends with is sent once, after
//! `SETTLED` without a change, and never while the user still holds the edge.
//! What the app changes by itself (the sidebar, Find, the text size) is one
//! step and is sent at once, as before.
use super::TerminalView;
use crate::app::Smoke;
use gpui::{Context, Edges, Pixels, Size, Task, Window};
use std::time::Duration;

/// How long the window must rest before the terminal takes its size.
pub(crate) const SETTLED: Duration = Duration::from_millis(150);

#[derive(Debug, Default)]
pub(crate) struct Settle {
    /// The window's size and the keyboard's insets in the last frame.
    seen: Option<(Size<Pixels>, Edges<Pixels>)>,
    /// The size of the terminal drawn last, for the next connection.
    pub(super) last: Option<sheprd_client::ConnectOptions>,
    /// What the first dial of a test asked for.
    #[cfg(test)]
    pub(super) dialed: std::sync::Arc<std::sync::OnceLock<sheprd_client::ConnectOptions>>,
    /// Runs until the window rested.
    hold: Option<Task<()>>,
    /// Host tests stand in for UIKit: an edge is being dragged.
    #[cfg(test)]
    pub(crate) dragging: bool,
}

impl Settle {
    /// Whether the window is still on its way to another size.
    pub(crate) fn holds(&self) -> bool {
        self.hold.is_some()
    }

    #[cfg(test)]
    fn dragging(&self) -> bool {
        self.dragging
    }

    #[cfg(not(test))]
    fn dragging(&self) -> bool {
        #[cfg(target_os = "ios")]
        return interactively_resizing();
        #[cfg(not(target_os = "ios"))]
        false
    }
}

/// Whether the user is dragging a window's edge. The app has one window, and
/// the scene says it from iPadOS 26 on, the oldest this app runs on.
#[cfg(all(target_os = "ios", not(test)))]
fn interactively_resizing() -> bool {
    use objc2_ui_kit::{UIApplication, UIWindowScene};
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return false;
    };
    UIApplication::sharedApplication(mtm)
        .connectedScenes()
        .iter()
        .filter_map(|scene| scene.downcast::<UIWindowScene>().ok())
        .any(|scene| scene.effectiveGeometry().isInteractivelyResizing())
}

impl TerminalView {
    /// Whether this view's terminal has a size to keep: one was sent on this
    /// connection, or to the same Herdr 2 space before (`core_size.rs`).
    pub(super) fn sized(&self) -> bool {
        self.size.is_some()
            || self.core.as_ref().is_some_and(|core| {
                self.last_core_size(&self.reconnect.target, core.name())
                    .is_some()
            })
    }
}

impl Smoke {
    /// Called by each frame of the terminal; whether it keeps its size.
    pub(super) fn hold_resize(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let now = (window.viewport_size(), self.platform_insets(window).ime);
        let moved = self.shell.settle.seen.replace(now) != Some(now);
        // The first size of a terminal is not a change of it.
        if !self.terminal.sized() {
            self.shell.settle.hold = None;
        } else if moved || (self.shell.settle.dragging() && !self.shell.settle.holds()) {
            self.settle_later(cx);
        }
        self.shell.settle.holds()
    }

    fn settle_later(&mut self, cx: &mut Context<Self>) {
        self.shell.settle.hold = Some(cx.spawn(async |weak, cx| {
            cx.background_executor().timer(SETTLED).await;
            let _ = weak.update(cx, |this, cx| {
                this.shell.settle.hold = None;
                // The frame that sends the terminal's new size, or waits
                // again while the edge is held.
                cx.notify();
            });
        }));
    }
}

/// Lets the window rest: the frame that sends the size it ended with.
#[cfg(test)]
pub(crate) fn settled(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
}

#[cfg(test)]
#[path = "../terminal_view_tests/settle.rs"]
mod tests;
