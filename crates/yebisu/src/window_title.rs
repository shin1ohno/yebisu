//! The window's title. herdr-uikit gives it to the text-entry accessibility
//! element of the focused terminal as its label, so VoiceOver and dictation
//! tools can name the place text goes to. iPadOS and macOS also show it in the
//! app switcher and Stage Manager, so it never carries a pane's or a host's
//! name: other people can see those places.
use gpui::WindowOptions;

/// The main window's options: named before its first frame.
pub(crate) fn window_options() -> WindowOptions {
    let mut options = WindowOptions::default();
    options.titlebar.get_or_insert_default().title = Some("yebisu".into());
    options
}

#[cfg(test)]
#[path = "window_title_tests.rs"]
mod tests;
