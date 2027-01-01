//! Where UIKit was told a clause is, and where it was painted.
//!
//! Every yebisu text field computes the offered rectangle by shaping the text
//! once more. The painted one must not come from the same computation, or a
//! wrong place would agree with itself, so the painter keeps the glyphs it
//! painted ([`Drawn`]) and the clause's place is read from them.
//!
//! Only a range that is not empty comes from UIKit's `firstRectForRange:`,
//! which places the candidate window; an empty one is a caret, which GPUI asks
//! for itself on many frames. Carets are not recorded.
use super::{State, privacy::Whose, tap, with};
use crate::input::Input;
use gpui::{Bounds, Pixels, Point, ShapedLine, point, px, size};
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use yebisu_check::event::{Asker, Event, Field, Rect};

/// UIKit asks before the text it just set is painted, and may ask again at once.
/// Places that still disagree after this long are what the owner sees.
pub(super) const SETTLE: Duration = Duration::from_millis(300);
/// Offered and painted agree within this many points; the check's own slack.
const SLACK: f32 = 2.0;

/// A line of text as it was painted.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    text: String,
    /// The byte each glyph begins at and its left edge in the window.
    glyphs: Vec<(usize, Pixels)>,
    right: Pixels,
    top: Pixels,
    height: Pixels,
    /// What the painter clipped it to.
    clip: Option<Bounds<Pixels>>,
}

impl Drawn {
    /// Keeps `line`, painted with its left top corner at `origin`.
    pub(crate) fn line(
        text: &str,
        line: &ShapedLine,
        origin: Point<Pixels>,
        height: Pixels,
        clip: Option<Bounds<Pixels>>,
    ) -> Self {
        Self {
            text: text.to_owned(),
            glyphs: line
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .map(|glyph| (glyph.index, origin.x + glyph.position.x))
                .collect(),
            right: origin.x + line.width,
            top: origin.y,
            height,
            clip,
        }
    }

    /// Where the bytes `range` of `text` are on the screen: `None` when another
    /// text was painted last, or a part of the range is clipped away.
    fn place(&self, text: &str, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        if self.text != text {
            return None;
        }
        let edge = |from: usize, to: usize| {
            self.glyphs
                .iter()
                .filter(|(at, _)| (from..to).contains(at))
                .map(|(_, x)| *x)
                .reduce(Pixels::min)
        };
        let left = edge(range.start, range.end)?;
        let right = edge(range.end, usize::MAX).unwrap_or(self.right);
        let place = Bounds::from_corners(
            point(left, self.top),
            point(right.max(left), self.top + self.height),
        );
        let visible = |clip: &Bounds<Pixels>| {
            place.left() >= clip.left() - px(0.5)
                && place.right() <= clip.right() + px(0.5)
                && place.top() >= clip.top() - px(0.5)
                && place.bottom() <= clip.bottom() + px(0.5)
        };
        self.clip.as_ref().is_none_or(visible).then_some(place)
    }
}

/// UIKit's last question about a clause.
pub(super) struct Ask {
    field: Field,
    text: String,
    bytes: Range<usize>,
    /// The clause from the start of the marked text, in UTF-16.
    range: (usize, usize),
    offered: Bounds<Pixels>,
    area: Bounds<Pixels>,
    /// The option "Candidate: Caret" offers the clause's start only.
    caret: bool,
    painted: Option<Bounds<Pixels>>,
    /// The answer was right once: what moves later is the paint.
    agreed: bool,
    recorded: Option<Event>,
    /// This question is in the record. When the grid changed its size since, it
    /// is `past`: what is painted now is no answer to it.
    answered: bool,
    past: bool,
    /// Since when the places disagree.
    since: Option<Instant>,
}

pub(super) fn rect(bounds: Bounds<Pixels>, scale: f32) -> Rect {
    Rect {
        x: f32::from(bounds.origin.x) * scale,
        y: f32::from(bounds.origin.y) * scale,
        w: f32::from(bounds.size.width) * scale,
        h: f32::from(bounds.size.height) * scale,
    }
}

impl Ask {
    fn look(&mut self, drawn: Option<&Drawn>) {
        self.painted = drawn
            .and_then(|drawn| drawn.place(&self.text, &self.bytes))
            .map(|place| {
                if self.caret {
                    // A caret has no width of its own on the screen.
                    Bounds::new(
                        place.origin,
                        size(self.offered.size.width, place.size.height),
                    )
                } else {
                    place
                }
            });
        if let Some(clip) = drawn
            .filter(|drawn| drawn.text == self.text)
            .and_then(|drawn| drawn.clip)
        {
            if self.area.size != clip.size {
                self.past |= self.answered;
                // The same place in another grid is another answer.
                self.recorded = None;
            }
            self.area = clip;
        }
    }

    fn event(&self, scale: f32) -> Event {
        Event::Candidate {
            range: self.range,
            offered: rect(self.offered, scale),
            painted: self.painted.map(|painted| rect(painted, scale)),
            area: rect(self.area, scale),
            asked_by: Asker::Uikit,
            field: None,
            shape: None,
        }
    }
}

/// UIKit asked where `range` of a field is and gets `offered`. `drawn` is what
/// the field painted last, `area` where it may paint.
pub(crate) fn asked<'a>(
    whose: impl Into<Whose<'a>>,
    input: &Input,
    range: &Range<usize>,
    offered: Bounds<Pixels>,
    area: Bounds<Pixels>,
    drawn: Option<&Drawn>,
    caret: bool,
) {
    let whose = whose.into();
    let field = whose.field;
    let Some(marked) = &input.marked else { return };
    if range.start >= range.end || range.start < marked.start || range.end > marked.end {
        return;
    }
    with(|state| {
        state.aim(&whose);
        if !state.may(field, &input.text) {
            return;
        }
        let last = state.ask.take();
        let range_in_mark = (range.start - marked.start, range.end - marked.start);
        // The same wrong answer given again is as old as the first one.
        let since = last
            .as_ref()
            .filter(|last| last.range == range_in_mark && last.offered == offered)
            .and_then(|last| last.since);
        let recorded = last
            .filter(|last| last.area.size == area.size)
            .and_then(|last| last.recorded);
        let mut ask = Ask {
            field,
            text: input.text.clone(),
            bytes: input.byte(range.start)..input.byte(range.end),
            range: range_in_mark,
            offered,
            area,
            caret,
            painted: None,
            agreed: false,
            recorded,
            answered: false,
            past: false,
            since,
        };
        ask.look(drawn);
        state.weigh(ask, tap::now());
    });
}

/// [`asked`] for a one-line field of a sheet, which answers from the line it
/// painted last.
pub(crate) fn asked_line<'a>(
    whose: impl Into<Whose<'a>>,
    input: &Input,
    range: &Range<usize>,
    offered: Option<Bounds<Pixels>>,
    drawn: Option<Drawn>,
) {
    if let (Some(offered), Some(drawn)) = (offered, drawn)
        && let Some(area) = drawn.clip
    {
        asked(whose, input, range, offered, area, Some(&drawn), false);
    }
}

/// `field` was painted again.
pub(crate) fn painted(field: Field, drawn: Option<&Drawn>) {
    with(|state| {
        let Some(mut ask) = state.ask.take() else {
            return;
        };
        if ask.field == field {
            ask.look(drawn);
            state.weigh(ask, tap::now());
        } else {
            state.ask = Some(ask);
        }
    });
}

/// The fact that says whether the last answer about the clause still holds:
/// `current`, `old` once the clause was painted elsewhere and UIKit did not ask
/// again, null without a question. The SDK tells UIKit of no change while text
/// is marked (`window/text_state.rs`), so after a rotation this is iPadOS's own
/// doing, and no wrong answer of yebisu's.
const PLACE: &str = "candidate_place";

impl State {
    fn place_is(&mut self, place: Option<&'static str>) {
        if self.last_place != place {
            self.last_place = place;
            self.emit(Event::Screen {
                key: PLACE.into(),
                value: place.into(),
            });
        }
    }

    /// Records `ask` once its places agree, or once they had time to.
    fn weigh(&mut self, mut ask: Ask, now: Instant) {
        let event = ask.event(self.scale);
        let agrees = matches!(&event, Event::Candidate { offered, painted: Some(painted), .. }
            if offered.near(painted, SLACK));
        let ripe = ask
            .since
            .is_some_and(|since| now.duration_since(since) >= SETTLE);
        if ripe && ask.agreed && !agrees {
            self.place_is(Some("old"));
        } else if agrees || ripe {
            if !ask.past && ask.recorded.as_ref() != Some(&event) {
                self.emit(event.clone());
                ask.recorded = Some(event);
            }
            // Asked before the paint in a new size, it is a question about that
            // size, and the answer counts once it is painted there.
            ask.answered |= !self.resized;
        } else if ask.since.is_none() {
            ask.since = Some(now);
        }
        if agrees {
            ask.since = None;
            ask.agreed = true;
            self.place_is(Some("current"));
        }
        self.ask = Some(ask);
    }

    /// A question still open after [`SETTLE`] is recorded as it stands.
    pub(super) fn settle_place(&mut self, now: Instant) {
        if let Some(ask) = self.ask.take() {
            self.weigh(ask, now);
        }
    }

    /// The marked text changed or went: its old place means nothing now.
    pub(super) fn forget_place(&mut self, field: Field) {
        if self.ask.as_ref().is_some_and(|ask| ask.field == field) {
            self.ask = None;
            self.place_is(None);
        }
    }
}
