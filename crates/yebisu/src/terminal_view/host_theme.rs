//! Tells a Herdr 1 server the colors terminals are drawn with, so programs
//! that ask for the background, or for light or dark, get yebisu's own, and
//! hear of a change. A Herdr 2 core takes them only from an attachment, which
//! the pinned `sheprd-core-client` does not let a consumer set.
use super::TerminalView;
use crate::{app::Smoke, theme::Theme, theme_picker::Palette};
use sheprd_client::{
    HostTheme,
    protocol::{ClientHostAppearance, ClientHostColor},
};

/// The theme a server was told last, on which connection and boot.
pub(crate) struct Told {
    generation: u64,
    boot: String,
    palette: Palette,
}

fn host_theme(theme: &Theme) -> HostTheme {
    let color = |rgb: u32| {
        let [_, r, g, b] = rgb.to_be_bytes();
        ClientHostColor { r, g, b }
    };
    let background = color(theme.background);
    let light = [background.r, background.g, background.b]
        .map(u32::from)
        .iter()
        .sum::<u32>()
        > 3 * 128;
    HostTheme {
        foreground: color(theme.foreground),
        background,
        palette: theme.palette.map(color),
        appearance: if light {
            ClientHostAppearance::Light
        } else {
            ClientHostAppearance::Dark
        },
    }
}

impl TerminalView {
    fn report_host_theme(&mut self, palette: Palette) {
        // Like all input, it waits for the first frame and for a switch.
        if self.core_mode
            || self.reconnect.suspended
            || self.navigating.is_some()
            || self.live.surface.is_none()
        {
            return;
        }
        let (Some(handle), Some(snapshot)) = (&self.link.handle, &self.live.snapshot) else {
            return;
        };
        let (generation, boot) = (self.link.generation, &snapshot.boot_id);
        if self.host_theme.as_ref().is_some_and(|told| {
            told.generation == generation && &told.boot == boot && told.palette == palette
        }) {
            return;
        }
        // A full queue leaves it untold: the next poll tries again.
        if handle
            .set_host_theme(boot, &host_theme(&Theme::from_palette(palette)))
            .is_ok()
        {
            self.host_theme = Some(Told {
                generation,
                boot: boot.clone(),
                palette,
            });
        }
    }
}

impl Smoke {
    /// Every connected host, on screen or not: its programs keep running.
    pub(super) fn report_host_themes(&mut self) {
        let palette = self.local_theme;
        for terminal in self.board.terminals_mut(&mut self.terminal) {
            terminal.report_host_theme(palette);
        }
    }
}

#[cfg(test)]
#[path = "../terminal_view_tests/host_theme.rs"]
mod tests;
