//! What UIKit's text view says, read without a callback of its own.
use crate::app::Smoke;
#[cfg(any(target_os = "ios", test))]
use gpui::Modifiers;
use gpui::Window;
#[cfg(any(target_os = "ios", test))]
use std::cell::Cell;
use yebisu_input::Native;

/// The keys that are down, modifiers not counted, from herdr-uikit's ledger
/// of presses. The ledger never forgets a press whose release it missed
/// (`press_ledger.rs`), and releases are missed while the app is not active.
#[cfg(any(target_os = "ios", test))]
#[derive(Default)]
pub(super) struct KeysDown {
    active: bool,
    /// Presses that began before the app became active.
    old: usize,
    /// How many of the presses herdr-uikit asked where to send
    /// (`is_routing`).
    routed: Cell<usize>,
}

/// What the ledger says at one moment.
#[cfg(any(target_os = "ios", test))]
#[derive(Clone, Copy)]
pub(super) struct Ledger {
    /// Modifiers are not in it any more.
    keys: usize,
    active: bool,
    /// A hardware keyboard is there and the ledger is right.
    known: bool,
}

#[cfg(any(target_os = "ios", test))]
impl Ledger {
    pub(super) fn new(keyed: usize, modifiers: Modifiers, active: bool, known: bool) -> Self {
        let Modifiers {
            control,
            alt,
            shift,
            platform,
            function,
        } = modifiers;
        let modifiers = [control, alt, shift, platform, function];
        let modifiers = modifiers.into_iter().filter(|down| *down).count();
        Self {
            keys: keyed.saturating_sub(modifiers),
            active,
            known,
        }
    }
}

#[cfg(any(target_os = "ios", test))]
impl KeysDown {
    pub(super) fn count(&mut self, now: Ledger) -> usize {
        if !std::mem::replace(&mut self.active, now.active) {
            self.old = now.keys;
        }
        self.old = self.old.min(now.keys);
        let down = self.down(now);
        // The app is told: what is asked from here on is not about routing.
        self.routed.set(down);
        down
    }

    fn down(&self, now: Ledger) -> usize {
        if now.active && self.active && now.known {
            now.keys.saturating_sub(self.old)
        } else {
            0
        }
    }

    /// Whether the question for the marked text is herdr-uikit's, about where
    /// a press goes. It enters the press in the ledger and asks this first
    /// (`view_class.rs` `pressesBegan`, `keys.rs` `uikit_first`), once for
    /// each press. What is asked later is asked for one of UIKit's callbacks,
    /// which can come for a press the app was never told of.
    fn is_routing(&self, now: Ledger) -> bool {
        let (down, routed) = (self.down(now), self.routed.get());
        let routing = down > routed;
        self.routed.set(if routing { routed + 1 } else { down });
        routing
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
        let now = self.ledger(view, window);
        Some(Native {
            responder: view.responder,
            keys_down: self.input_port.keys_down.count(now),
        })
    }

    #[cfg(any(target_os = "ios", test))]
    fn ledger(&self, view: View, window: &Window) -> Ledger {
        Ledger::new(
            view.keyed,
            window.modifiers(),
            window.is_window_active(),
            view.complete && self.hardware_keyboard_attached(),
        )
    }

    /// Whether herdr-uikit asks for the marked text to route a press.
    pub(super) fn routes_press(&self, window: &Window) -> bool {
        #[cfg(any(target_os = "ios", test))]
        {
            #[cfg(test)]
            let view = self.input_port.view;
            #[cfg(not(test))]
            let view = view(window);
            view.is_some_and(|view| {
                let now = self.ledger(view, window);
                self.input_port.keys_down.is_routing(now)
            })
        }
        #[cfg(not(any(target_os = "ios", test)))]
        {
            let _ = window;
            false
        }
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
