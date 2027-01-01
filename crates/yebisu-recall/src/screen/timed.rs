//! A screen with recorded time, for the one thing that depends on it.

use super::Screen;
use crate::model::{Event, Moment};

/// How long a terminal waits for the end of a synchronized update before it
/// shows what it has.
pub const UPDATE_MS: u64 = 150;

/// A [`Screen`] that shows a synchronized update when a terminal would have.
///
/// The host that writes keyframes and the player that starts from them must
/// both use this. A program can be resized in the middle of an update that it
/// never ends, and then the order of the two decides what is on the screen.
pub struct TimedScreen {
    screen: Screen,
    /// The pending update by its number, and when it began.
    update: Option<(u64, Moment)>,
}

impl TimedScreen {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            screen: Screen::new(cols, rows),
            update: None,
        }
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Applies an event and returns whether the screen may look different,
    /// because of it or of the time since the last one.
    pub fn apply(&mut self, at: Moment, event: &Event) -> bool {
        let late = self.pass(at);
        let size = (self.screen.cols(), self.screen.rows());
        self.screen.apply(event);
        self.update = self.screen.sync_pending().then(|| match self.update {
            Some(update) if update.0 == self.screen.syncs() => update,
            _ => (self.screen.syncs(), at),
        });
        let changed = match event {
            Event::Output(_) | Event::Paint { .. } => self.update.is_none(),
            Event::Size { .. } => size != (self.screen.cols(), self.screen.rows()),
            _ => false,
        };
        late || changed
    }

    /// Time passes without an event. Returns whether an update shows now.
    pub fn pass(&mut self, at: Moment) -> bool {
        let late = self.due().is_some_and(|due| due <= at);
        if late {
            self.screen.end_sync();
            self.update = None;
        }
        late
    }

    /// When the pending update will show if its program does not end it.
    pub fn due(&self) -> Option<Moment> {
        self.update.map(|(_, began)| began.plus(UPDATE_MS))
    }

    /// [`Screen::keyframe`]. A pending update waits anew from the keyframe
    /// on, so while [`due`](Self::due) is set a host better waits with it.
    pub fn keyframe(&mut self) -> Vec<u8> {
        self.screen.keyframe()
    }
}
