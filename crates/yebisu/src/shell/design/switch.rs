//! Changes the screen of the running app, in both directions and without a
//! restart (Settings › Sidebar › Screen).
//!
//! Nearly everything asks `design::current()` in every frame. What does not
//! is brought along here: what the parts of a design remember between frames,
//! and what a connection does for a design. Connections stay up: a new one
//! would end the boot and the epoch that queued input and the drawn surface
//! belong to, and with them what is being typed. Terminals get their size
//! from the next frame's layout, as after any other change of it.
use crate::{app::Smoke, settings::screen_design::ScreenDesign};
use gpui::Context;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the new screen is drawn. Every thread of the app reads it.
static NEW: AtomicBool = AtomicBool::new(false);

// The app's own tests run beside each other in one process: each has a screen
// of its own, or one that changes it would change what the others draw.
#[cfg(test)]
thread_local! {
    static NEW_IN_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this process is a test of the app's own, and not the lab, which
/// runs one whole app with its threads.
#[cfg(test)]
pub(crate) fn is_shared() -> bool {
    #[cfg(ux_lab)]
    return !crate::ux_lab::on();
    #[cfg(not(ux_lab))]
    true
}

/// The screen chosen in Settings.
pub(crate) fn screen() -> ScreenDesign {
    #[cfg(test)]
    if is_shared() {
        return of(NEW_IN_TEST.get());
    }
    of(NEW.load(Ordering::Acquire))
}

const fn of(new: bool) -> ScreenDesign {
    if new {
        ScreenDesign::New
    } else {
        ScreenDesign::AsBefore
    }
}

/// Draws nothing itself: `draw_screen` brings the app along.
pub(crate) fn set(screen: ScreenDesign) {
    let new = screen == ScreenDesign::New;
    #[cfg(test)]
    if is_shared() {
        NEW_IN_TEST.set(new);
        return;
    }
    NEW.store(new, Ordering::Release);
}

impl Smoke {
    /// Draws `screen` from the next frame on.
    pub(crate) fn draw_screen(&mut self, screen: ScreenDesign, cx: &mut Context<Self>) {
        let before = super::current();
        set(screen);
        if super::current() == before {
            // The same screen, or the lab chose what is drawn.
            return;
        }
        // An answer that could still be taken back was given all the same.
        self.type_held_answers();
        self.shell.attention.start_over();
        self.shell.pad = Default::default();
        self.shell.advance = Default::default();
        self.shell.digest = Default::default();
        for view in self.board.terminals(&self.terminal) {
            if let Some(core) = &view.core {
                core.follow_design();
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "switch_tests.rs"]
mod tests;
