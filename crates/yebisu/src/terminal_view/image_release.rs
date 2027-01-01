//! When a picture's texture leaves the graphics memory (herdr-app #22): once
//! its image left the connection's set and no placement shows it any more
//! (`image_slots.rs`), when the terminal has no frame to draw, and after a
//! while off screen, where no paint would come to release it.
use super::{Entry, IDLE, ImageCache, OWN, State};
use crate::{app::Smoke, terminal_painter::TerminalPainter};
use gpui::{App, RenderImage, Window};
use sheprd_client::SurfaceImages;
use std::{sync::Arc, time::Instant};

impl ImageCache {
    /// Ends the paint of one target: gives up the textures whose image left
    /// the connection's set and that no placement shows or waits for. One this
    /// app read itself (Herdr 2) is in no such set: idleness and the budget
    /// release it.
    pub(super) fn release_left(&mut self, images: &SurfaceImages) -> Vec<Arc<RenderImage>> {
        let left = |(serial, entry): &(&u64, &Entry)| {
            let known = entry.key.as_ref().and_then(|key| images.get(key));
            **serial < OWN
                && !matches!(entry.state, State::Decoding)
                && known.is_none_or(|image| image.serial() != **serial)
        };
        if !self.entries.iter().any(|entry| left(&entry)) {
            return Vec::new();
        }
        let held = self.slots.held(self.frame);
        let gone: Vec<u64> = self
            .entries
            .iter()
            .filter(|entry| left(entry) && !held.contains(entry.0))
            .map(|(serial, _)| *serial)
            .collect();
        gone.iter()
            .filter_map(|serial| self.entries.remove(serial))
            .filter_map(|entry| {
                self.bytes -= entry.bytes;
                match entry.state {
                    State::Ready(texture) => Some(texture),
                    State::Decoding | State::Failed => None,
                }
            })
            .collect()
    }

    /// Gives up every texture, for a terminal with no frame to draw. A decode
    /// still running ends in a mailbox nobody reads.
    pub(crate) fn release_all(&mut self) -> Vec<Arc<RenderImage>> {
        self.slots = Default::default();
        self.finished = Default::default();
        self.decoding = 0;
        self.bytes = 0;
        let mut released = std::mem::take(&mut self.replaced);
        released.extend(
            self.entries
                .drain()
                .filter_map(|(_, entry)| match entry.state {
                    State::Ready(texture) => Some(texture),
                    State::Decoding | State::Failed => None,
                }),
        );
        released
    }

    #[cfg(test)]
    pub(crate) fn ready_textures(&self) -> Vec<Arc<RenderImage>> {
        self.entries
            .values()
            .filter_map(|entry| match &entry.state {
                State::Ready(texture) => Some(texture.clone()),
                State::Decoding | State::Failed => None,
            })
            .collect()
    }

    /// `release_all` once nothing was painted for as long as an unused
    /// texture is kept: a terminal off screen draws no frame to release them.
    pub(crate) fn release_unseen(&mut self, now: Instant) -> Vec<Arc<RenderImage>> {
        let unseen = |entry: &Entry| now.saturating_duration_since(entry.used) >= IDLE;
        if self.entries.is_empty() || !self.entries.values().all(unseen) {
            return Vec::new();
        }
        self.release_all()
    }
}

impl TerminalPainter {
    /// Releases every image, for a paint without a frame.
    pub(crate) fn release_images(&mut self, window: &mut Window) {
        for texture in self.images.release_all() {
            let _ = window.drop_image(texture);
        }
    }

    /// Releases every image of a terminal that goes away.
    pub(crate) fn retire_images(&mut self, cx: &mut App) {
        drop_textures(self.images.release_all(), cx);
    }
}

impl Smoke {
    /// Releases the images of the hosts off screen once they are unused.
    pub(crate) fn release_hidden_images(&mut self, now: Instant, cx: &mut App) {
        for terminal in self
            .board
            .hidden
            .values_mut()
            .chain(self.board.hidden_core.values_mut())
        {
            drop_textures(terminal.painter.images.release_unseen(now), cx);
        }
    }
}

/// Deferred, as the window being updated is out of the application's list.
fn drop_textures(textures: Vec<Arc<RenderImage>>, cx: &mut App) {
    if !textures.is_empty() {
        cx.defer(move |cx| {
            for texture in textures {
                cx.drop_image(texture, None);
            }
        });
    }
}
