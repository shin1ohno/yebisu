//! Which input source and keyboard type. A dead key ends with a change of
//! either, and nobody tells the app (docs/uikit-facts.md F70).
#![cfg_attr(
    all(target_os = "ios", not(test)),
    allow(
        unsafe_code,
        reason = "reads the public textInputMode through Objective-C"
    )
)]
use crate::app::Smoke;
use gpui::{Context, Window};

/// Kept to compare and for nothing else: no report and no trace has it, and the
/// core hears only that it changed.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Source {
    /// The hash of the language's name. Two layouts of one language look alike.
    language: usize,
    keyboard: bool,
}

impl Smoke {
    /// Before each key, and with each frame while an accent waits.
    pub(super) fn hear_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Source {
            language: self.language(),
            keyboard: self.hardware_keyboard_attached(),
        };
        if std::mem::replace(&mut self.input_port.source, now) != now {
            let effects = self.input_port.core.source_changes();
            self.carry_out(effects, Some(window), cx);
        }
    }

    #[cfg(test)]
    fn language(&self) -> usize {
        self.input_port.language
    }
    #[cfg(not(any(target_os = "ios", test)))]
    #[expect(clippy::unused_self, reason = "a test puts its own there")]
    fn language(&self) -> usize {
        0
    }

    /// The application answers as the text view does, which is asked at each
    /// press for the same (F54).
    #[cfg(all(target_os = "ios", not(test)))]
    #[expect(clippy::unused_self, reason = "a test puts its own there")]
    fn language(&self) -> usize {
        use objc2::{class, msg_send, runtime::AnyObject};
        // SAFETY: public properties of UIKit, read on the main thread, where
        // GPUI calls the app. Each may be nil, and none is kept.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
            let Some(app) = app.as_ref() else { return 0 };
            let mode: *mut AnyObject = msg_send![app, textInputMode];
            let Some(mode) = mode.as_ref() else { return 0 };
            let language: *mut AnyObject = msg_send![mode, primaryLanguage];
            let Some(language) = language.as_ref() else {
                return 0;
            };
            msg_send![language, hash]
        }
    }
}
