//! What UIKit's text view says, read without a callback of its own.
use crate::app::Smoke;
use gpui::Window;
use yebisu_input::Native;

impl Smoke {
    /// The state `Core::observe` wants; `None` where there is no UIKit.
    pub(super) fn native_state(&self, window: &Window) -> Option<Native> {
        #[cfg(test)]
        {
            let _ = window;
            self.input_port.native
        }
        #[cfg(all(target_os = "ios", not(test)))]
        {
            /// Nobody holds a key longer: the press ledger lost its release
            /// and never forgets it (herdr-uikit `press_ledger.rs`).
            const LOST: std::time::Duration = std::time::Duration::from_secs(60);
            let handle = window.window_handle();
            let session = herdr_uikit::text_input_session_state(handle)?;
            let hold = herdr_uikit::native_hardware_hold(handle)?;
            Some(Native {
                responder: session.first_responder,
                keys_down: hold.held()
                    && !hold.overflow
                    && hold.oldest.is_none_or(|age| age < LOST),
            })
        }
        #[cfg(not(any(target_os = "ios", test)))]
        {
            let _ = window;
            None
        }
    }
}
