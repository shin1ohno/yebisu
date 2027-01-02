//! A frame on its way to the screen. It acknowledges itself, so no path
//! through the app can forget to and stall the host.

use std::sync::atomic::{AtomicBool, Ordering};

use yebisu_scene_wire::{Frame, Notes, Scene};

use crate::{KeyWindow, Uplink};

/// One frame, the epoch of its tile ids, and the connection it came from.
///
/// It is acknowledged when it is [`painted`](Self::painted), or dropped without
/// that, as when its window closed. One that a newer frame of its window
/// replaces stays silent: the newer one's acknowledgement covers it. So a
/// screen that stands still stops the host after a few frames, instead of asking
/// for one after another that nobody sees.
#[derive(Debug)]
pub struct Shown {
    frame: Frame,
    epoch: u32,
    uplink: Uplink,
    done: AtomicBool,
}

impl Shown {
    pub(crate) fn new(frame: Frame, epoch: u32, uplink: Uplink) -> Self {
        Self {
            frame,
            epoch,
            uplink,
            done: AtomicBool::new(false),
        }
    }

    pub fn scene(&self) -> &Scene {
        &self.frame.scene
    }

    /// Regions, text and caret of this very picture.
    pub fn notes(&self) -> &Notes {
        &self.frame.notes
    }

    /// The scene and notes for a closure that outlives this value.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Textures may be cached by this and a tile id: no two connections of a
    /// link share an epoch.
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn window(&self) -> u32 {
        self.frame.scene.window
    }

    /// For [`Keys::set_window`](crate::Keys::set_window).
    pub fn key_window(&self) -> KeyWindow {
        KeyWindow {
            connection: self.uplink.connection(),
            win: self.window(),
            accepts_text: self.notes().accepts_text,
        }
    }

    /// Where input on this picture goes.
    pub fn uplink(&self) -> &Uplink {
        &self.uplink
    }

    /// Call once it is on the screen; more calls change nothing. The host may
    /// then send the next frame.
    pub fn painted(&self) {
        if !self.done.swap(true, Ordering::Relaxed) {
            self.uplink.acknowledge(self.epoch, self.frame.id);
        }
    }

    /// Whether both have the same picture, and differ at most in their notes.
    pub fn same_picture(&self, other: &Self) -> bool {
        (self.epoch, self.frame.id) == (other.epoch, other.frame.id)
    }

    /// Takes the place of `older`, a frame of the same window that will not be
    /// painted any more. Call it before the older one is dropped.
    pub fn replaces(&self, older: &Self) {
        let done = older.done.swap(true, Ordering::Relaxed);
        if self.same_picture(older) {
            // Only the notes are new, so a painted picture stays painted.
            self.done.store(done, Ordering::Relaxed);
        }
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.painted();
    }
}
