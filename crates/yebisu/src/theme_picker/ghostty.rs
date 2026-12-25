//! The terminal colours of a host's own Ghostty config, read after a tap in
//! Settings › Theme and kept on the iPad. The host decides nothing but
//! colours: every value is parsed again here from bounded, untrusted text.
mod parse;
pub(crate) mod read;
mod store;
mod view;

use crate::theme::{Selected, Theme};
pub(crate) use parse::parse;
use std::sync::Arc;
pub(crate) use store::{patch_local, read_local};

/// Longest drawn host name kept with a palette, in characters.
const MAX_HOST: usize = 64;

/// Why a read brought no colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    /// The host has no Ghostty config, or one that sets no colour.
    #[error("No Ghostty colours found on {{host}}.")]
    Missing,
    #[error("{{host}} did not let its Ghostty config be read.")]
    Denied,
    #[error("The Ghostty theme named on {{host}} was not found there.")]
    ThemeMissing,
    #[error("The Ghostty config on {{host}} is too large to read.")]
    TooLarge,
    #[error("The Ghostty colours of {{host}} could not be understood.")]
    Malformed,
    /// The demo herd is no machine, so there is no config to ask it for.
    #[error("{{host}} runs inside this app and has no Ghostty colours to read.")]
    Demo,
    #[error("{{host}} did not answer in time.")]
    Timeout,
    #[error("The Ghostty colours of {{host}} could not be read.")]
    Failed,
}

impl Error {
    /// The line under the row, naming the host the read was for.
    pub(crate) fn message(self, host: &str) -> String {
        self.to_string().replace("{host}", host)
    }
}

/// Ghostty's `bold-color`: a colour for bold text, or the bright variant of
/// its palette colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bold {
    Bright,
    Colour(u32),
}

/// One resolved set of colours. What the config leaves out is Ghostty's own
/// default, so the terminal looks as it does on the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Colours {
    background: u32,
    foreground: u32,
    cursor: Option<u32>,
    bold: Option<Bold>,
    selection_background: Option<u32>,
    selection_foreground: Option<u32>,
    palette: [u32; 256],
}

impl Default for Colours {
    fn default() -> Self {
        // Entries 16 to 255 are the xterm cube and greys in both.
        let mut palette = Theme::default().palette;
        palette[..16].copy_from_slice(&[
            0x1d1f21, 0xcc6666, 0xb5bd68, 0xf0c674, 0x81a2be, 0xb294bb, 0x8abeb7, 0xc5c8c6,
            0x666666, 0xd54e53, 0xb9ca4a, 0xe7c547, 0x7aa6da, 0xc397d8, 0x70c0b1, 0xeaeaea,
        ]);
        Self {
            background: 0x282c34,
            foreground: 0xffffff,
            cursor: None,
            bold: None,
            selection_background: None,
            selection_foreground: None,
            palette,
        }
    }
}

impl Colours {
    /// The painter's theme. The search and selection accent stays the app's.
    /// Plain text, an IME composition and the cursor are always to be seen,
    /// whatever the host's file says.
    fn theme(&self) -> Theme {
        let visible = |colour, other| super::ink::visible(colour, self.background, other);
        let foreground = visible(self.foreground, super::ink::strongest(self.background));
        Theme {
            background: self.background,
            foreground,
            cursor: visible(self.cursor.unwrap_or(foreground), foreground),
            bold: match self.bold {
                Some(Bold::Colour(colour)) => Some(visible(colour, foreground)),
                Some(Bold::Bright) | None => None,
            },
            bold_is_bright: self.bold == Some(Bold::Bright),
            muted: super::ink::mix(self.background, foreground, 0.45),
            selected: Selected {
                background: self.selection_background,
                foreground: self.selection_foreground,
            },
            palette: self.palette,
            ..Theme::default()
        }
    }
}

/// Colours together with the name of the host they were read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Imported {
    host: String,
    colours: Colours,
}

impl Imported {
    pub(crate) fn new(host: &str, colours: Colours) -> Self {
        let host = host
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_HOST)
            .collect();
        Self { host, colours }
    }

    fn label(&self) -> String {
        format!("Ghostty ({})", self.host)
    }
}

/// The third theme choice: the last palette read, and whether it is in use.
/// A built-in choice keeps the palette, so one tap switches back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HostTheme {
    pub(crate) selected: bool,
    pub(crate) palette: Option<Arc<Imported>>,
}

impl HostTheme {
    /// The palette in use, if the third choice is the selected one.
    pub(crate) fn active(&self) -> Option<&Imported> {
        self.palette.as_deref().filter(|_| self.selected)
    }

    pub(crate) fn theme(&self) -> Option<Theme> {
        self.active().map(|imported| imported.colours.theme())
    }
}

#[cfg(test)]
#[path = "ghostty/parse_tests.rs"]
mod parse_tests;
#[cfg(all(test, unix))]
#[path = "ghostty/reader_tests.rs"]
mod reader_tests;
#[cfg(test)]
#[path = "ghostty/store_tests.rs"]
mod store_tests;
#[cfg(all(test, not(target_os = "ios")))]
#[path = "ghostty/view_tests.rs"]
mod view_tests;
