//! What UIKit's text view says, read without a callback of its own.
use crate::app::Smoke;
#[cfg(any(target_os = "ios", test))]
use gpui::Modifiers;
use gpui::{Context, Window};
#[cfg(any(target_os = "ios", test))]
use std::cell::Cell;
use yebisu_input::Native;

/// The keys that are down, modifiers not counted, from herdr-uikit's ledger
/// of presses. The ledger never forgets a press whose release it missed
/// (`press_ledger.rs`), and releases are missed while the app is not active:
/// a Command-click on an address opens another app, where Command goes up.
#[cfg(any(target_os = "ios", test))]
#[derive(Default)]
pub(super) struct KeysDown {
    active: bool,
    /// Presses that began before the app became active, modifiers too.
    old: usize,
    /// The modifiers that were said to be down then and are still: their
    /// presses are among `old`, or not in the ledger.
    stale: Modifiers,
    /// How many of the presses herdr-uikit asked where to send
    /// (`is_routing`).
    routed: Cell<usize>,
}

/// What the ledger says at one moment.
#[cfg(any(target_os = "ios", test))]
#[derive(Clone, Copy)]
pub(super) struct Ledger {
    /// Presses of keys and modifiers.
    pub keyed: usize,
    pub modifiers: Modifiers,
    pub active: bool,
    /// A hardware keyboard is there and the ledger is right.
    pub known: bool,
}

/// The modifiers of both, or of `all` alone.
#[cfg(any(target_os = "ios", test))]
fn modifiers(all: Modifiers, others: Modifiers, in_both: bool) -> Modifiers {
    Modifiers {
        control: all.control && others.control == in_both,
        alt: all.alt && others.alt == in_both,
        shift: all.shift && others.shift == in_both,
        platform: all.platform && others.platform == in_both,
        function: all.function && others.function == in_both,
    }
}

#[cfg(any(target_os = "ios", test))]
impl KeysDown {
    /// The keys that are down now.
    pub(super) fn count(&mut self, now: Ledger) -> usize {
        if !std::mem::replace(&mut self.active, now.active) {
            self.old = now.keyed;
            self.stale = now.modifiers;
        }
        self.old = self.old.min(now.keyed);
        self.stale = modifiers(self.stale, now.modifiers, true);
        let down = self.down(now);
        self.routed.set(self.routed.get().min(down));
        down
    }

    fn down(&self, now: Ledger) -> usize {
        if now.active && self.active && now.known {
            let held = modifiers(now.modifiers, self.stale, false);
            let held = usize::from(held.number_of_modifiers());
            now.keyed.saturating_sub(self.old + held)
        } else {
            0
        }
    }

    /// Whether the question for the marked text is herdr-uikit's, about where
    /// a press goes. It enters the press in the ledger and asks this first
    /// (`view_class.rs` `pressesBegan`, `keys.rs` `uikit_first`), once for
    /// each press. What is asked later is asked for one of UIKit's callbacks,
    /// which can come for a press the app was never told of. Before UIKit asks
    /// for the text it marked itself it has marked text or asked for the
    /// selection (F18, F19, herdr-uikit `text_state.rs`), and
    /// `is_callback` was called.
    fn is_routing(&self, now: Ledger) -> bool {
        let (down, routed) = (self.down(now), self.routed.get());
        let routing = down > routed;
        self.routed.set(if routing { routed + 1 } else { down });
        routing
    }

    fn is_callback(&self, now: Ledger) {
        self.routed.set(self.down(now));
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
        let view = self.view(window)?;
        let now = self.ledger(view, window);
        Some(Native {
            responder: view.responder,
            keys_down: self.input_port.keys_down.count(now),
        })
    }

    #[cfg(test)]
    fn view(&self, _: &Window) -> Option<View> {
        self.input_port.view
    }
    #[cfg(all(target_os = "ios", not(test)))]
    #[expect(clippy::unused_self, reason = "a test puts its own view there")]
    fn view(&self, window: &Window) -> Option<View> {
        view(window)
    }

    #[cfg(any(target_os = "ios", test))]
    fn ledger(&self, view: View, window: &Window) -> Ledger {
        Ledger {
            keyed: view.keyed,
            modifiers: window.modifiers(),
            active: window.is_window_active(),
            known: view.complete && self.hardware_keyboard_attached(),
        }
    }

    /// `before_input` for a press the app is offered. Another one can be in
    /// the ledger already, from the same call, and herdr-uikit has not asked
    /// about that one yet. A chord with Command or Control goes to the app
    /// without a question.
    pub(super) fn before_press(
        &mut self,
        asked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(any(target_os = "ios", test))]
        let routed = self.input_port.keys_down.routed.get() + usize::from(!asked);
        self.before_input(window, cx);
        #[cfg(any(target_os = "ios", test))]
        {
            let told = &self.input_port.keys_down.routed;
            told.set(told.get().min(routed));
        }
        #[cfg(not(any(target_os = "ios", test)))]
        let _ = asked;
    }

    /// UIKit calls, or asks for something else than where a press goes.
    pub(super) fn asked_by_uikit(&self, window: &Window) {
        #[cfg(any(target_os = "ios", test))]
        if let Some(view) = self.view(window) {
            let now = self.ledger(view, window);
            self.input_port.keys_down.is_callback(now);
        }
        #[cfg(not(any(target_os = "ios", test)))]
        let _ = window;
    }

    /// Whether herdr-uikit asks for the marked text to route a press.
    pub(super) fn routes_press(&self, window: &Window) -> bool {
        #[cfg(any(target_os = "ios", test))]
        {
            self.view(window).is_some_and(|view| {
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
