//! Raw pointer points into steps, by the rules of GPUI's recognizer.
//!
//! Only the browser needs this: in the app GPUI does it. Like GPUI it follows
//! one finger at a time and ignores the others. It makes no momentum.
use super::{LONG_PRESS_MS, Millis, Phase, Source, Step, TOUCH_SLOP};

/// A coordinate further out than this is not a place on a screen.
const MAX_PLACE: f32 = 100_000.0;

/// What a pointer event turned out to be.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Recognized {
    /// Nothing yet, or nothing at all.
    #[default]
    None,
    /// A touch that lifted where it started.
    Tap {
        /// Where the finger lifted, from the left.
        x: f32,
        /// Where the finger lifted, from the top.
        y: f32,
    },
    /// A touch at rest for [`LONG_PRESS_MS`].
    LongPress {
        /// Where the finger went down, from the left.
        x: f32,
        /// Where the finger went down, from the top.
        y: f32,
    },
    /// One step of a pan, on the axis that its first movement chose.
    Step(Step),
}

#[derive(Clone, Copy, Debug)]
struct Touch {
    id: u64,
    start: (f32, f32),
    last: (f32, f32),
    began: Millis,
    state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Still within the slop: a tap, a long press or a pan.
    Pending,
    Panning {
        sideways: bool,
    },
    LongPressed,
}

/// Follows the pointers of one surface.
#[derive(Clone, Debug, Default)]
pub struct Recognizer {
    touch: Option<Touch>,
}

impl Recognizer {
    /// Takes one pointer event of the finger `id`.
    pub fn pointer(&mut self, id: u64, phase: Phase, x: f32, y: f32, at: Millis) -> Recognized {
        let place = (x.abs() <= MAX_PLACE && y.abs() <= MAX_PLACE).then_some((x, y));
        if phase == Phase::Started {
            return self.started(id, place, at);
        }
        let Some(mut touch) = self.touch.filter(|touch| touch.id == id) else {
            return Recognized::None;
        };
        // A lift at a malformed place still ends the touch, where it was.
        let place = place.unwrap_or(touch.last);
        match phase {
            Phase::Started => Recognized::None,
            Phase::Moved => {
                let recognized = touch.moved(place, at);
                self.touch = Some(touch);
                recognized
            }
            Phase::Ended => {
                self.touch = None;
                match touch.state {
                    State::Pending => Recognized::Tap {
                        x: place.0,
                        y: place.1,
                    },
                    State::Panning { sideways } => {
                        Recognized::Step(touch.step(Phase::Ended, place, sideways, at))
                    }
                    State::LongPressed => Recognized::None,
                }
            }
            Phase::Cancelled => self.cancel(at),
        }
    }

    /// Takes the time; call it only where a long press does something.
    // Elsewhere a slow touch stays a tap, as in GPUI when nobody claims it.
    pub fn tick(&mut self, now: Millis) -> Recognized {
        let Some(touch) = self.touch.as_mut() else {
            return Recognized::None;
        };
        let rested = now
            .since(touch.began)
            .is_some_and(|rest| rest >= LONG_PRESS_MS);
        if touch.state != State::Pending || !rested {
            return Recognized::None;
        }
        touch.state = State::LongPressed;
        Recognized::LongPress {
            x: touch.start.0,
            y: touch.start.1,
        }
    }

    /// Drops the touch under way, as when the window loses the pointer.
    pub fn cancel(&mut self, at: Millis) -> Recognized {
        match self.touch.take() {
            Some(touch) if matches!(touch.state, State::Panning { .. }) => {
                Recognized::Step(touch.step(Phase::Cancelled, touch.last, true, at))
            }
            _ => Recognized::None,
        }
    }

    fn started(&mut self, id: u64, place: Option<(f32, f32)>, at: Millis) -> Recognized {
        if self.touch.is_some_and(|touch| touch.id != id) {
            return Recognized::None;
        }
        // The same finger cannot go down twice: the end of the old touch was
        // lost, so it is over.
        let recognized = self.cancel(at);
        self.touch = place.map(|place| Touch {
            id,
            start: place,
            last: place,
            began: at,
            state: State::Pending,
        });
        recognized
    }
}

impl Touch {
    fn moved(&mut self, place: (f32, f32), at: Millis) -> Recognized {
        let step = match self.state {
            State::Pending => {
                let (dx, dy) = (place.0 - self.start.0, place.1 - self.start.1);
                if dx.hypot(dy) <= TOUCH_SLOP {
                    self.last = place;
                    return Recognized::None;
                }
                let sideways = dx.abs() > dy.abs();
                self.state = State::Panning { sideways };
                // The first step carries the slop too: the content catches up
                // with the finger.
                self.last = self.start;
                self.step(Phase::Started, place, sideways, at)
            }
            State::Panning { sideways } => self.step(Phase::Moved, place, sideways, at),
            State::LongPressed => return Recognized::None,
        };
        self.last = place;
        Recognized::Step(step)
    }

    fn step(&self, phase: Phase, place: (f32, f32), sideways: bool, at: Millis) -> Step {
        let (dx, dy) = (place.0 - self.last.0, place.1 - self.last.1);
        Step {
            phase,
            dx: if sideways { dx } else { 0.0 },
            dy: if sideways { 0.0 } else { dy },
            at,
            source: Source::Finger,
        }
    }
}
