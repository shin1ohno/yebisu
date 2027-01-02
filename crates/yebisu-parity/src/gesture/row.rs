//! Rows that slide sideways to show their actions.
use super::settle::settle;
use super::track::{Heading, Track, movement};
use super::{LayoutDirection, Millis, Phase, Source, Step};

/// Speed at the lift, in points per second, that opens or closes a row
/// wherever it is.
const FLICK_SPEED: f32 = 300.0;
/// Part of the row that a full swipe must pass.
const FULL_SWIPE_PART: f32 = 0.6;
/// A full swipe must also pass the buttons by this much.
const FULL_SWIPE_BEYOND: f32 = 24.0;
/// Most actions on one side; the row's menu holds the others.
const MAX_ACTIONS: usize = 4;
const SETTLE_MS: u64 = 200;
/// Rows that slide home at once; an older one jumps there.
const MAX_SLIDES: usize = 8;

/// The side of a row that its actions are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Where a line of text starts; a swipe to the right shows it in English.
    Leading,
    /// Where a line of text ends.
    Trailing,
}

/// One button beside a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActionSpec<A> {
    /// What the button does.
    pub id: A,
    /// The button's width in points.
    pub width: f32,
    /// It loses something, so only a press on the button runs it.
    pub destructive: bool,
    /// A swipe across the row runs it, unless it is destructive.
    pub full_swipe: bool,
}

/// The buttons of one row, from the row's edge inwards on each side.
#[derive(Clone, Debug, PartialEq)]
pub struct RowActions<A> {
    /// The buttons where a line of text starts.
    pub leading: Vec<ActionSpec<A>>,
    /// The buttons where a line of text ends.
    pub trailing: Vec<ActionSpec<A>>,
}

impl<A> Default for RowActions<A> {
    fn default() -> Self {
        Self {
            leading: Vec::new(),
            trailing: Vec::new(),
        }
    }
}

impl<A> RowActions<A> {
    /// The buttons to draw on `side`: the first four.
    pub fn shown(&self, side: Side) -> &[ActionSpec<A>] {
        let actions = match side {
            Side::Leading => &self.leading,
            Side::Trailing => &self.trailing,
        };
        actions.get(..MAX_ACTIONS).unwrap_or(actions)
    }

    /// How far a row of `width` moves to show `side`'s buttons.
    pub fn room(&self, side: Side, width: f32) -> f32 {
        let buttons: f32 = self.shown(side).iter().map(|a| usable(a.width)).sum();
        usable(buttons).min(usable(width))
    }
}

/// `width`, or 0 when it is not a width.
fn usable(width: f32) -> f32 {
    if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    }
}

/// What a step did. Draw the rows again after anything but `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RowEffect<K, A> {
    /// Nothing changed.
    #[default]
    None,
    /// A row moves.
    Redraw,
    /// `row` is open now, and every other row is closed.
    Opened {
        /// The row that opened.
        row: K,
        /// The side whose buttons it shows.
        side: Side,
    },
    /// `row` was open and closes.
    Closed {
        /// The row that closes.
        row: K,
    },
    /// A full swipe: run `action` on `row`, which goes back. No row is open.
    Commit {
        /// The row that was swiped.
        row: K,
        /// The action to run.
        action: A,
    },
}

/// What one side of a row allowed when the gesture started.
#[derive(Clone, Copy, Debug)]
struct Edge<A> {
    room: f32,
    /// The full swipe's action, and the distance that it must pass.
    full: Option<(A, f32)>,
}

/// A row that the gesture moves.
#[derive(Clone, Copy, Debug)]
struct Grip<A> {
    sign: f32,
    side: Side,
    edge: Edge<A>,
    /// How far the gesture has pulled the row towards showing `side`.
    along: f32,
    /// Where the row stops.
    most: f32,
}

impl<A> Grip<A> {
    /// The row's offset on screen.
    fn offset(&self) -> f32 {
        self.along.clamp(0.0, self.most) * self.sign
    }
}

#[derive(Clone, Copy, Debug)]
struct Gesture<K, A> {
    row: K,
    dir: LayoutDirection,
    width: f32,
    leading: Edge<A>,
    trailing: Edge<A>,
    track: Track,
    /// `None` until the movement is clearly sideways.
    grip: Option<Grip<A>>,
}

#[derive(Clone, Copy, Debug)]
struct Open<K> {
    row: K,
    side: Side,
    offset: f32,
}

/// A row on its way to where it rests.
#[derive(Clone, Copy, Debug)]
struct Slide<K> {
    row: K,
    from: f32,
    to: f32,
    at: Millis,
}

impl<K> Slide<K> {
    /// The offset at `now`, or `None` when the row has arrived. A clock that
    /// went back also ends the slide, so that no slide runs for ever.
    fn offset(&self, now: Millis) -> Option<f32> {
        let passed = now.since(self.at).filter(|ms| *ms < SETTLE_MS)?;
        let left = 1.0 - passed as f32 / SETTLE_MS as f32;
        Some(self.to + (self.from - self.to) * left * left * left)
    }
}

/// The sideways swipes of one list: at most one gesture and one open row.
// `K` names a row by what it is, never by its place, because rows can reorder
// under the finger. The gesture keeps the row, the actions and the width that
// it started with.
#[derive(Clone, Debug)]
pub struct RowSwipe<K, A> {
    gesture: Option<Gesture<K, A>>,
    open: Option<Open<K>>,
    slides: Vec<Slide<K>>,
    reduce_motion: bool,
}

impl<K, A> Default for RowSwipe<K, A> {
    fn default() -> Self {
        Self {
            gesture: None,
            open: None,
            slides: Vec::new(),
            reduce_motion: false,
        }
    }
}

impl<K: Clone + Eq, A: Copy> RowSwipe<K, A> {
    /// Takes one step that the platform delivered to `row`. Only a `Started`
    /// step reads the other arguments.
    // So the caller can pass on every later step, also one that arrives over
    // another row or none: a trackpad's coast follows the pointer.
    pub fn step(
        &mut self,
        row: &K,
        actions: &RowActions<A>,
        width: f32,
        dir: LayoutDirection,
        s: Step,
    ) -> RowEffect<K, A> {
        if s.source == Source::Wheel {
            return RowEffect::None;
        }
        if s.phase == Phase::Started {
            let dropped = self.cancel(s.at);
            self.gesture = Some(Gesture {
                row: row.clone(),
                dir,
                width: usable(width),
                leading: edge(actions, Side::Leading, width, s.source),
                trailing: edge(actions, Side::Trailing, width, s.source),
                track: Track::begin(s),
                grip: None,
            });
            return match self.pull(s) {
                RowEffect::None if dropped => RowEffect::Redraw,
                effect => effect,
            };
        }
        let Some(gesture) = self
            .gesture
            .as_mut()
            .filter(|gesture| gesture.track.source == s.source)
        else {
            return RowEffect::None;
        };
        match s.phase {
            Phase::Started | Phase::Moved => {
                gesture.track.moved(s);
                self.pull(s)
            }
            Phase::Ended => {
                gesture.track.ended(s);
                let pulled = self.pull(s);
                match (self.lift(s.at), pulled) {
                    (RowEffect::None, pulled) => pulled,
                    // The lift's own step closed another row and moved none.
                    (RowEffect::Redraw, RowEffect::Closed { row }) => RowEffect::Closed { row },
                    (lifted, _) => lifted,
                }
            }
            Phase::Cancelled => redraw(self.cancel(s.at)),
        }
    }

    /// How far right of its place `row` is at `now`; negative is left.
    pub fn offset(&self, row: &K, now: Millis) -> f32 {
        if let Some(grip) = self.grip(row) {
            return grip.offset();
        }
        self.slides
            .iter()
            .find(|slide| slide.row == *row)
            .and_then(|slide| slide.offset(now))
            .unwrap_or_else(|| self.rest(row))
    }

    /// The action that a lift would run now, to show it before it happens.
    pub fn armed(&self, row: &K) -> Option<A> {
        let grip = self.grip(row)?;
        let (action, beyond) = grip.edge.full?;
        (grip.along > beyond).then_some(action)
    }

    /// True when `row` rests with its buttons in view.
    pub fn is_open(&self, row: &K) -> bool {
        self.open.as_ref().is_some_and(|open| open.row == *row)
    }

    /// The row that rests with its buttons in view, and which ones.
    pub fn open_row(&self) -> Option<(&K, Side)> {
        self.open.as_ref().map(|open| (&open.row, open.side))
    }

    /// True while a row slides to its place and the list needs more frames.
    pub fn is_moving(&self, now: Millis) -> bool {
        self.slides.iter().any(|slide| slide.offset(now).is_some())
    }

    /// With reduced motion rows jump to their place, but still follow a finger.
    pub fn set_reduce_motion(&mut self, on: bool) {
        self.reduce_motion = on;
        if on {
            self.slides.clear();
        }
    }

    /// Closes the open row and drops the gesture; true when a row moves.
    pub fn close_all(&mut self, now: Millis) -> bool {
        let dropped = self.cancel(now);
        self.close(now).is_some() || dropped
    }

    /// Forgets the rows that `alive` refuses, gesture included; true when it did.
    pub fn retain(&mut self, alive: impl Fn(&K) -> bool) -> bool {
        let gone = |row: &K| !alive(row);
        let gesture = self.gesture.take_if(|gesture| gone(&gesture.row));
        let open = self.open.take_if(|open| gone(&open.row));
        let slides = self.slides.len();
        self.slides.retain(|slide| !gone(&slide.row));
        gesture.is_some() || open.is_some() || slides != self.slides.len()
    }

    fn grip(&self, row: &K) -> Option<&Grip<A>> {
        let gesture = self.gesture.as_ref().filter(|g| g.row == *row)?;
        gesture.grip.as_ref()
    }

    /// Where `row` stays when nothing moves it.
    fn rest(&self, row: &K) -> f32 {
        self.open
            .as_ref()
            .filter(|open| open.row == *row)
            .map_or(0.0, |open| open.offset)
    }

    /// Applies the movement of `s`, which the track already has.
    fn pull(&mut self, s: Step) -> RowEffect<K, A> {
        let Some(gesture) = self.gesture.as_mut() else {
            return RowEffect::None;
        };
        if let Some(grip) = gesture.grip.as_mut() {
            let before = grip.offset();
            grip.along += movement(s.dx) * grip.sign;
            if s.source == Source::Trackpad {
                // A coast that runs on past the stop is not remembered.
                grip.along = grip.along.clamp(0.0, grip.most);
            }
            let moved = grip.offset() != before;
            return self.arrive(s).unwrap_or_else(|| redraw(moved));
        }
        match gesture.track.heading {
            None => RowEffect::None,
            Some(Heading::Vertical) => {
                self.gesture = None;
                self.close(s.at)
                    .map_or(RowEffect::None, |row| RowEffect::Closed { row })
            }
            Some(Heading::Left | Heading::Right) => self.take_hold(s),
        }
    }

    /// The first sideways movement: takes hold of the row where it is now,
    /// and closes any other row.
    fn take_hold(&mut self, s: Step) -> RowEffect<K, A> {
        let Some(mut gesture) = self.gesture.take() else {
            return RowEffect::None;
        };
        let from = self.offset(&gesture.row, s.at);
        let closed = if self.is_open(&gesture.row) {
            None
        } else {
            self.close(s.at)
        };
        let held = self.open.as_ref().map(|open| open.side);
        // A row that is already to one side never crosses to the other.
        let side = held
            .or_else(|| gesture.dir.side(from))
            .or_else(|| gesture.dir.side(gesture.track.x))
            .unwrap_or(Side::Trailing);
        let mut edge = match side {
            Side::Leading => gesture.leading,
            Side::Trailing => gesture.trailing,
        };
        if held.is_some() {
            // A gesture that starts on an open row can only close it.
            edge.full = None;
        }
        let sign = gesture.dir.sign(side);
        let stop = if edge.full.is_some() {
            gesture.width
        } else {
            edge.room
        };
        // A row caught on its way from further out does not jump to its stop.
        let most = stop.max(from * sign);
        let mut along = (from + gesture.track.x) * sign;
        if s.source == Source::Trackpad {
            along = along.clamp(0.0, most);
        }
        let grip = Grip {
            sign,
            side,
            edge,
            along,
            most,
        };
        let moved = grip.offset() != from;
        gesture.grip = Some(grip);
        self.gesture = Some(gesture);
        match closed {
            // If this row has arrived too, the next step says so.
            Some(row) => RowEffect::Closed { row },
            None => self.arrive(s).unwrap_or_else(|| redraw(moved)),
        }
    }

    /// Opens or closes a trackpad's row as soon as it is all the way there.
    // Its `Ended` comes after the coast, seconds later, and a click before that
    // must find the row as it looks. At the end itself, `lift` decides.
    fn arrive(&mut self, s: Step) -> Option<RowEffect<K, A>> {
        if s.source != Source::Trackpad || s.phase == Phase::Ended {
            return None;
        }
        let gesture = self.gesture.as_ref()?;
        let grip = gesture.grip.as_ref()?;
        let room = grip.edge.room;
        if self.is_open(&gesture.row) {
            if grip.along > 0.0 {
                return None;
            }
            return self
                .open
                .take()
                .map(|open| RowEffect::Closed { row: open.row });
        }
        if room <= 0.0 || grip.along < room {
            return None;
        }
        let (row, side) = (gesture.row.clone(), grip.side);
        self.open = Some(Open {
            row: row.clone(),
            side,
            offset: room * grip.sign,
        });
        Some(RowEffect::Opened { row, side })
    }

    /// The finger lifted: the row runs its action, opens or closes.
    fn lift(&mut self, at: Millis) -> RowEffect<K, A> {
        let Some(Gesture {
            row,
            track,
            grip: Some(grip),
            ..
        }) = self.gesture.take()
        else {
            return RowEffect::None;
        };
        let from = grip.offset();
        let speed = track.speed(at) * grip.sign;
        let full = grip.edge.full.filter(|(_, beyond)| grip.along > *beyond);
        let room = grip.edge.room;
        let flicked = speed > FLICK_SPEED && grip.along > 0.0;
        let opens = flicked || settle(-grip.along, room) != 0.0;
        let was_open = self.is_open(&row);
        if speed >= -FLICK_SPEED {
            if let Some((action, _)) = full {
                self.open = None;
                self.slide(&row, from, 0.0, at);
                return RowEffect::Commit { row, action };
            }
            if opens && room > 0.0 {
                let offset = room * grip.sign;
                self.slide(&row, from, offset, at);
                self.open = Some(Open {
                    row: row.clone(),
                    side: grip.side,
                    offset,
                });
                return if was_open {
                    redraw(from != offset)
                } else {
                    RowEffect::Opened {
                        row,
                        side: grip.side,
                    }
                };
            }
        }
        self.open = None;
        self.slide(&row, from, 0.0, at);
        if was_open {
            RowEffect::Closed { row }
        } else {
            redraw(from != 0.0)
        }
    }

    /// Drops the gesture; its row goes back to where it was at rest. True
    /// when the row moves.
    fn cancel(&mut self, at: Millis) -> bool {
        let Some(Gesture {
            row,
            grip: Some(grip),
            ..
        }) = self.gesture.take()
        else {
            return false;
        };
        let (from, to) = (grip.offset(), self.rest(&row));
        self.slide(&row, from, to, at);
        from != to
    }

    /// Closes the open row and says which one it was.
    fn close(&mut self, at: Millis) -> Option<K> {
        let from = self.offset(&self.open.as_ref()?.row, at);
        let open = self.open.take()?;
        self.slide(&open.row, from, 0.0, at);
        Some(open.row)
    }

    fn slide(&mut self, row: &K, from: f32, to: f32, at: Millis) {
        self.slides
            .retain(|slide| slide.row != *row && slide.offset(at).is_some());
        if self.reduce_motion || from == to {
            return;
        }
        if self.slides.len() >= MAX_SLIDES {
            self.slides.remove(0);
        }
        self.slides.push(Slide {
            row: row.clone(),
            from,
            to,
            at,
        });
    }
}

fn redraw<K, A>(moved: bool) -> RowEffect<K, A> {
    if moved {
        RowEffect::Redraw
    } else {
        RowEffect::None
    }
}

/// What `side` allows a gesture of `source` on a row of `width`.
fn edge<A: Copy>(actions: &RowActions<A>, side: Side, width: f32, source: Source) -> Edge<A> {
    let room = actions.room(side, width);
    let beyond = (usable(width) * FULL_SWIPE_PART).max(room + FULL_SWIPE_BEYOND);
    Edge {
        room,
        // Nobody sees when the fingers leave a trackpad, and a coast must not
        // run anything.
        full: actions
            .shown(side)
            .iter()
            .find(|action| action.full_swipe && !action.destructive)
            .filter(|_| source == Source::Finger && usable(width) > 0.0)
            .map(|action| (action.id, beyond)),
    }
}
