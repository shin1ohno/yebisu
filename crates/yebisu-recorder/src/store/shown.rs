//! What the recording of one terminal shows at its end. A player gets to the
//! same screen, for both are fed the same events.
//!
//! An emulator with its history takes more than a megabyte. Most terminals of a
//! night are quiet, so theirs is replaced by the drawing that makes it again.
//! Nobody asks what is shown for minutes on end, so output waits here until it is
//! worth waking the emulator: drawing much at once costs half as much.

use alacritty_terminal::{grid::Dimensions, index::Line};
use yebisu_recall::{
    model::{Entry, Event, Moment, PaintReason},
    screen::{HISTORY, Screen, TimedScreen},
    tap::{Nothing, Tap, row_text},
};

/// What waits to be drawn, at most, with [`EACH`] for every event.
const WAITING: usize = 64 << 10;
const EACH: usize = 64;

pub(super) struct Shown {
    /// The emulator, unless it rests.
    screen: Option<Box<TimedScreen>>,
    /// Its size and the drawing that makes it again while it does.
    resting: (u16, u16, Vec<u8>),
    /// Output that came since and is not drawn yet, and what it takes.
    waiting: Vec<(Moment, Event)>,
    weight: usize,
    /// When the emulator last had something to do, by the steady clock.
    pub drawn: Moment,
}

impl Shown {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            screen: Some(Box::new(TimedScreen::new(cols, rows))),
            resting: (cols, rows, Vec::new()),
            waiting: Vec::new(),
            weight: 0,
            drawn: Moment(0),
        }
    }

    pub fn is_awake(&self) -> bool {
        self.screen.is_some()
    }

    /// Gives the emulator back until something is drawn again.
    pub fn rest(&mut self) {
        if !self.is_awake() || !self.is_settled() {
            return;
        }
        if let Some(mut screen) = self.screen.take() {
            let mut drawing = screen.keyframe();
            drawing.shrink_to_fit();
            self.resting = (screen.screen().cols(), screen.screen().rows(), drawing);
        }
    }

    fn wake(&mut self, at: Moment) -> &mut TimedScreen {
        let (cols, rows, drawing) = &mut self.resting;
        self.screen.get_or_insert_with(|| {
            let mut screen = Box::new(TimedScreen::new(*cols, *rows));
            screen.apply(at, &keyframe(std::mem::take(drawing)));
            screen
        })
    }

    /// Draws what waits.
    fn catch_up(&mut self) {
        let waiting = std::mem::take(&mut self.waiting);
        self.weight = 0;
        for (at, event) in &waiting {
            self.wake(*at).apply(*at, event);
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

    /// Takes an event that is recorded. The answer is whether the emulator had
    /// something to do.
    pub fn feed(&mut self, at: Moment, event: &Event) -> bool {
        match event {
            Event::Output(bytes) => {
                self.weight += bytes.len() + EACH;
                self.waiting.push((at, event.clone()));
                if self.weight < WAITING {
                    return false;
                }
                self.catch_up();
            }
            Event::Paint { .. } | Event::Size { .. } => {
                self.catch_up();
                self.wake(at).apply(at, event);
            }
            // The others draw nothing, but an update can end with the time.
            _ => {
                if self.is_awake() || !self.waiting.is_empty() {
                    self.weight += EACH;
                    self.waiting.push((at, Event::Paused));
                }
                return false;
            }
        }
        true
    }

    pub fn size(&self) -> (u16, u16) {
        let resting = (self.resting.0, self.resting.1);
        self.screen.as_ref().map_or(resting, |screen| {
            (screen.screen().cols(), screen.screen().rows())
        })
    }

    /// Whether no synchronized update is under way: a drawing made during one
    /// makes a player wait for its end anew.
    pub fn is_settled(&mut self) -> bool {
        self.catch_up();
        let screen = self.screen.as_ref();
        screen.is_none_or(|screen| screen.due().is_none())
    }

    fn drawing(&mut self) -> Vec<u8> {
        self.catch_up();
        match &mut self.screen {
            Some(screen) => screen.keyframe(),
            None => self.resting.2.clone(),
        }
    }

    /// The drawing a segment starts with.
    pub fn keyframe(&mut self) -> Event {
        keyframe(self.drawing())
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
        tap.paint(PaintReason::Keyframe, &self.drawing());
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

fn keyframe(bytes: Vec<u8>) -> Event {
    Event::Paint {
        reason: PaintReason::Keyframe,
        bytes,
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
