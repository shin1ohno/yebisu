//! What UIKit's text view says, read without a callback of its own.
use crate::app::Smoke;
#[cfg(any(target_os = "ios", test))]
use gpui::Modifiers;
use gpui::Window;
use yebisu_input::Native;

/// The keys that are down, modifiers not counted, from herdr-uikit's ledger of presses. The ledger
/// never forgets a press whose release it missed (`press_ledger.rs`), and
/// releases are missed while the app is not active.
#[cfg(any(target_os = "ios", test))]
#[derive(Default)]
pub(super) struct KeysDown {
    active: bool,
    /// Presses that began before the app became active.
    old: usize,
}

#[cfg(any(target_os = "ios", test))]
impl KeysDown {
    /// `keyed` counts modifiers too. `known`: a hardware keyboard is there and
    /// the ledger is right.
    pub(super) fn count(
        &mut self,
        keyed: usize,
        modifiers: Modifiers,
        active: bool,
        known: bool,
    ) -> usize {
        let Modifiers {
            control,
            alt,
            shift,
            platform,
            function,
        } = modifiers;
        let modifiers = [control, alt, shift, platform, function];
        let keys = keyed.saturating_sub(modifiers.into_iter().filter(|down| *down).count());
        if !std::mem::replace(&mut self.active, active) {
            self.old = keys;
        }
        self.old = self.old.min(keys);
        if active && known { keys - self.old } else { 0 }
    }
}

/// What herdr-uikit says of the window's text view and its presses.
#[cfg(any(target_os = "ios", test))]
#[derive(Clone, Copy)]
pub(crate) struct View {
    pub responder: bool,
    /// Presses of keys and modifiers in the ledger.
    pub keyed: usize,
    /// The ledger lost no press.
    pub complete: bool,
}

impl Smoke {
    /// The state `Core::observe` wants; `None` where there is no UIKit.
    #[cfg(any(target_os = "ios", test))]
    pub(super) fn native_state(&mut self, window: &Window) -> Option<Native> {
        #[cfg(test)]
        let view = self.input_port.view?;
        #[cfg(not(test))]
        let view = view(window)?;
        let known = view.complete && self.hardware_keyboard_attached();
        Some(Native {
            responder: view.responder,
            keys_down: self.input_port.keys_down.count(
                view.keyed,
                window.modifiers(),
                window.is_window_active(),
                known,
            ),
        })
    }
    #[cfg(not(any(target_os = "ios", test)))]
    pub(super) fn native_state(&mut self, _: &Window) -> Option<Native> {
        None
    }
}

#[cfg(all(target_os = "ios", not(test)))]
fn view(window: &Window) -> Option<View> {
    let handle = window.window_handle();
    let session = herdr_uikit::text_input_session_state(handle)?;
    let hold = herdr_uikit::native_hardware_hold(handle)?;
    Some(View {
        responder: session.first_responder,
        keyed: usize::from(hold.keyed),
        complete: !hold.overflow,
    })
}
