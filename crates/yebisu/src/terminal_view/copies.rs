//! When a program's copy (OSC 52, Herdr 1 and Herdr 2) may reach the iPad's
//! pasteboard: as it arrives in the open terminal of an app on screen. One
//! that arrived while the app was in the background is dropped, so the return
//! never puts an old text over what was copied in another app meanwhile.
use crate::{app::Smoke, live::Live};
use gpui::{AppLifecyclePhase, ClipboardItem, Context};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Copies {
    #[default]
    Write,
    /// The app is in the background, on links it still holds.
    Away,
    /// Back, with what arrived meanwhile not yet dropped.
    Returned,
}

impl Copies {
    /// `phase` through `connection_phase`: a minimised Mac window stays.
    pub(crate) fn lifecycle(&mut self, phase: AppLifecyclePhase) {
        *self = match (phase, *self) {
            (AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected, _) => Self::Away,
            (AppLifecyclePhase::Active | AppLifecyclePhase::Foreground, Self::Away) => {
                Self::Returned
            }
            (_, now) => now,
        };
    }
}

impl Smoke {
    /// Every poll of the open terminal, before its update is taken.
    pub(super) fn settle_copies(&mut self) {
        if self.copies == Copies::Returned && self.terminal.link.drop_copies() {
            self.copies = Copies::Write;
        }
    }

    pub(super) fn write_copies(&self, live: &mut Live, cx: &mut Context<Self>) {
        for text in live.clipboard.drain(..) {
            if self.copies == Copies::Write {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }
    }
}

// The background grace's seams are host-test only (grace.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "copies_tests.rs"]
mod tests;
