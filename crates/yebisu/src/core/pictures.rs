//! Pictures that programs print on Herdr 2 (F39). herdr-core passes a
//! program's output through as raw bytes and the pinned emulator drops the
//! Kitty graphics commands in it, so the terminal is put together here
//! (`terminal.rs`): the same connection and the same emulator, with the
//! commands read on the way in (`scanner.rs`) and carried out exactly between
//! the text before and after them (`board.rs`).
//!
//! The emulator's own grid carries where a picture is (`marks.rs`). A picture
//! whose rows it no longer has is not drawn at all.
//!
//! Everything a program sends is untrusted and bounded: below, and the
//! longest control data (`command.rs`). Only data in the command itself is
//! read, never a file or shared memory. Answers carry numbers and fixed text,
//! and only an attachment that may type sends them, after its first paint.
mod board;
mod command;
mod decode;
mod marks;
mod missing;
mod scanner;
mod scene;
mod store;
pub(super) mod terminal;
mod upload;

pub(crate) use scene::Item;
pub(super) use terminal::{PictureTerminal, attach};

use std::sync::atomic::{AtomicUsize, Ordering};

/// Images wider or taller are refused, as kitty and Ghostty do.
const MAX_SIDE: u32 = 10_000;
/// Pixels of one image: 64 MiB decoded.
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
/// Bytes of one image as sent, when they are compressed or a PNG.
const MAX_ENCODED: usize = 32 * 1024 * 1024;
/// Decoded bytes one screen of a terminal keeps.
const MAX_TERMINAL_BYTES: usize = 96 * 1024 * 1024;
/// Bytes of all terminals together, those on their way in included.
const MAX_TOTAL_BYTES: usize = 192 * 1024 * 1024;
/// Images one screen of a terminal keeps.
const MAX_IMAGES: usize = 256;
/// Placements one screen of a terminal keeps.
const MAX_PLACEMENTS: usize = 1024;
/// Rows all placements of a screen may mark, so that finding them is quick.
const MAX_ANCHORS: usize = 16 * 1024;
/// Pictures drawn on one screen at once.
const MAX_ITEMS: usize = 1024;
/// Rows and columns one placement may cover.
const MAX_CELLS: u32 = 2_000;

/// A preview draws no pictures; the cells a program prints for one are blank
/// there rather than a glyph no font has.
pub(super) fn hide_placeholders(update: &mut sheprd_backend::SurfaceUpdate) {
    use sheprd_backend::SurfaceUpdate;
    match update {
        SurfaceUpdate::Frame(frame) => {
            marks::take(&mut frame.cells);
        }
        SurfaceUpdate::Rows { rows, .. } => {
            for row in rows {
                marks::take(&mut row.cells);
            }
        }
        _ => {}
    }
}

impl super::Session {
    /// Told at every poll: a host kept connected behind another, or never
    /// opened, does not speak for a terminal nobody sees.
    pub(crate) fn show(&self, shown: bool) {
        self.shown.store(shown, Ordering::Release);
    }
}

/// Memory counted against `MAX_TOTAL_BYTES` while this lives.
#[derive(Debug, Default)]
pub(super) struct Held(usize);

static TOTAL: AtomicUsize = AtomicUsize::new(0);

impl Held {
    /// Counts `more` bytes; false, and nothing counted, when there is no room.
    fn grow(&mut self, more: usize) -> bool {
        let room = TOTAL.try_update(Ordering::AcqRel, Ordering::Acquire, |total| {
            total
                .checked_add(more)
                .filter(|total| *total <= MAX_TOTAL_BYTES)
        });
        if room.is_ok() {
            self.0 += more;
        }
        room.is_ok()
    }
}

/// How many bytes over the limit `more` would be, once `freed` are gone.
fn over(more: usize, freed: usize) -> usize {
    TOTAL
        .load(Ordering::Acquire)
        .saturating_sub(freed)
        .saturating_add(more)
        .saturating_sub(MAX_TOTAL_BYTES)
}

impl Drop for Held {
    fn drop(&mut self) {
        TOTAL.fetch_sub(self.0, Ordering::AcqRel);
    }
}

#[cfg(test)]
#[path = "pictures/attack_tests.rs"]
mod attack_tests;

#[cfg(test)]
#[path = "pictures/pane_tests.rs"]
mod pane_tests;

#[cfg(test)]
#[path = "pictures/same_tests.rs"]
mod same_tests;

#[cfg(test)]
#[path = "pictures/window_tests.rs"]
mod window_tests;
