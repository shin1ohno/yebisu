//! The window's title. herdr-uikit gives it to the text-entry accessibility
//! element of the focused terminal as its label, so VoiceOver and dictation
//! tools can name the place text goes to; iPadOS and macOS also show it in the
//! app switcher and Stage Manager.
use crate::app::Smoke;
use gpui::{Window, WindowOptions};

/// The title while no terminal has the keys.
const APP: &str = "yebisu";
/// The most characters each part of the title keeps.
const MAX_CHARS: usize = 80;

/// The title last given to the window; empty before the first frame.
#[derive(Default)]
pub(crate) struct WindowTitle(String);

/// The main window's options: named before its first frame.
pub(crate) fn window_options() -> WindowOptions {
    let mut options = WindowOptions::default();
    options.titlebar.get_or_insert_default().title = Some(APP.into());
    options
}

/// The focused pane and its host, or the app's name when neither has a text.
fn title(pane: Option<&str>, host: &str) -> String {
    let parts: Vec<String> = [pane.unwrap_or_default(), host]
        .into_iter()
        .map(one_line)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        APP.to_owned()
    } else {
        parts.join(" · ")
    }
}

/// Pane names come from programs and daemons: no line breaks, control
/// characters or marks that reorder the text, and a bounded length.
fn one_line(text: &str) -> String {
    let line: String = text
        .chars()
        .filter(|c| !reorders(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_CHARS)
        .collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn reorders(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

impl Smoke {
    /// Each frame: the title follows the terminal that has the keys. Another
    /// field or a sheet with the keys is not that terminal.
    pub(crate) fn sync_window_title(&mut self, window: &mut Window) {
        let wanted = if self.terminal.open && self.terminal_focus.is_focused(window) {
            let host = self.setup.host_name(&self.terminal.reconnect.target);
            title(self.terminal.focused_pane_name().as_deref(), host.display())
        } else {
            APP.to_owned()
        };
        if self.window_title.0 != wanted {
            window.set_window_title(&wanted);
            self.window_title.0 = wanted;
        }
    }
}

#[cfg(test)]
#[path = "window_title_tests.rs"]
mod tests;
