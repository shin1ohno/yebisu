//! What the recording of one terminal shows at its end. A player gets to the
//! same screen, for both are fed the same events.

use alacritty_terminal::{grid::Dimensions, index::Line};
use yebisu_recall::{
    model::{Entry, Event, Moment, PaintReason},
    screen::{HISTORY, Screen, TimedScreen},
    tap::{Nothing, Tap, row_text},
};

pub(super) struct Shown {
    screen: TimedScreen,
}

impl Shown {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            screen: TimedScreen::new(cols, rows),
        }
    }

    /// The screen at the end of `entries`, which start as a segment does.
    pub fn after(entries: &[Entry]) -> Self {
        let mut shown = Self::new(80, 24);
        let last = entries.iter().rposition(|entry| is_keyframe(&entry.event));
        let start = last.unwrap_or(0);
        let size = entries[..start]
            .iter()
            .rfind(|entry| matches!(entry.event, Event::Size { .. }));
        for entry in size.into_iter().chain(&entries[start..]) {
            shown.feed(entry.at, &entry.event);
        }
        shown
    }

    pub fn feed(&mut self, at: Moment, event: &Event) {
        self.screen.apply(at, event);
    }

    pub fn size(&self) -> (u16, u16) {
        let screen = self.screen.screen();
        (screen.cols(), screen.rows())
    }

    /// Whether no synchronized update is under way: a drawing made during one
    /// makes a player wait for its end anew.
    pub fn is_settled(&self) -> bool {
        self.screen.due().is_none()
    }

    /// The drawing a segment starts with.
    pub fn keyframe(&mut self) -> Event {
        Event::Paint {
            reason: PaintReason::Keyframe,
            bytes: self.screen.keyframe(),
        }
    }

    /// Forgets the rows above the screen, and draws what is left as a paint.
    pub fn screen_alone(&mut self) -> Event {
        let (cols, rows) = self.size();
        let mut bare = Screen::with_history(cols, rows, 0);
        bare.apply(&self.keyframe());
        Event::Paint {
            reason: PaintReason::AttachedAgain,
            bytes: bare.keyframe(),
        }
    }

    /// The last rows, oldest first: some history, and then the whole screen.
    pub fn tail(&mut self) -> Vec<String> {
        let (cols, rows) = self.size();
        // Only a drawing gives the history out.
        let mut tap = Tap::new(cols, rows, HISTORY, Nothing);
        tap.paint(PaintReason::Keyframe, &self.screen.keyframe());
        let grid = tap.grid();
        // A full-screen program has no history; that of the shell behind it is
        // not what comes before this screen.
        let above = i32::try_from(grid.history_size()).unwrap_or(0);
        let below = i32::try_from(tap.rows()).unwrap_or(0);
        (-above..below)
            .map(|line| {
                let mut text = String::new();
                row_text(&grid[Line(line)][..], &mut text);
                text
            })
            .collect()
    }
}

pub(super) fn is_keyframe(event: &Event) -> bool {
    matches!(
        event,
        Event::Paint {
            reason: PaintReason::Keyframe,
            ..
        }
    )
}

#[cfg(test)]
#[path = "shown_tests.rs"]
mod tests;
