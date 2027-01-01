//! Where UIKit was told a clause is, and where it was painted.
//!
//! Every yebisu text field computes the offered rectangle by shaping the text
//! once more. The painted one must not come from the same computation, or a
//! wrong place would agree with itself, so the painter keeps the glyphs it
//! painted ([`Drawn`]) and the clause's place is read from them.
//!
//! Only a range that is not empty comes from UIKit's `firstRectForRange:`,
//! which places the candidate window; an empty one is the caret, which GPUI asks
//! for itself on many frames. It is recorded as GPUI's, once per change.
use super::{State, parts, privacy::Whose, tap, with};
use crate::input::Input;
use gpui::{Bounds, Pixels, Point, ShapedLine, point, px};
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use yebisu_check::event::{Asker, Event, Field, Rect, Shape};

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
        let place = self.span(range)?;
        let visible = |clip: &Bounds<Pixels>| {
            place.left() >= clip.left() - px(0.5)
                && place.right() <= clip.right() + px(0.5)
                && place.top() >= clip.top() - px(0.5)
                && place.bottom() <= clip.bottom() + px(0.5)
        };
        self.clip.as_ref().is_none_or(visible).then_some(place)
    }

    /// The same of the painted text, whatever the painter clipped away. An
    /// empty range is the edge where it begins.
    fn span(&self, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        let edge = |from: usize, to: usize| {
            self.glyphs
                .iter()
                .filter(|(at, _)| (from..to).contains(at))
                .map(|(_, x)| *x)
                .reduce(Pixels::min)
        };
        let after = |at: usize| edge(at, usize::MAX).unwrap_or(self.right);
        let (left, right) = if range.is_empty() {
            (after(range.start), after(range.start))
        } else {
            (edge(range.start, range.end)?, after(range.end))
        };
        Some(Bounds::from_corners(
            point(left, self.top),
            point(right.max(left), self.top + self.height),
        ))
    }

    /// The part of the painted text that is marked in `input`, or all of it
    /// where the painter paints nothing but the composition.
    fn marked(&self, input: Option<&Input>) -> Option<(&str, Bounds<Pixels>)> {
        let Some(input) = input else {
            return Some((&self.text, self.span(&(0..self.text.len()))?));
        };
        let marked = input.marked.as_ref()?;
        let range = input.byte(marked.start)..input.byte(marked.end);
        // The painter may have another text than the field.
        let text = self
            .text
            .get(range.clone())
            .filter(|text| !text.is_empty())?;
        Some((text, self.span(&range)?))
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
    shape: Shape,
    asked_by: Asker,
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
        self.painted = drawn.and_then(|drawn| drawn.place(&self.text, &self.bytes));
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
            asked_by: self.asked_by,
            field: Some(self.field),
            shape: Some(self.shape),
        }
    }

    /// Whether the offered place is the painted one: of a clause all of it, of a
    /// caret where it begins, and no more than a cell.
    fn agrees(&self, event: &Event, cell: Option<f32>) -> bool {
        let Event::Candidate {
            offered,
            painted: Some(painted),
            range,
            ..
        } = event
        else {
            return false;
        };
        let here = (offered.x - painted.x).abs() <= SLACK && (offered.y - painted.y).abs() <= SLACK;
        if range.0 == range.1 {
            here
        } else if self.shape == Shape::Caret {
            here && cell.is_none_or(|cell| offered.w <= cell + SLACK)
        } else {
            offered.near(painted, SLACK)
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
    if range.start > range.end || range.start < marked.start || range.end > marked.end {
        return;
    }
    // UIKit asks about a clause, GPUI about the caret.
    let asked_by = if range.is_empty() {
        Asker::Gpui
    } else {
        Asker::Uikit
    };
    with(|state| {
        state.aim(&whose);
        if !state.may(field, &input.text) {
            return;
        }
        let last = state.slot(asked_by).take();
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
            shape: if caret { Shape::Caret } else { Shape::Clause },
            asked_by,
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

/// `field` was painted again. `input` is what it holds, for a field that paints
/// more than its composition.
pub(crate) fn painted(field: Field, drawn: Option<&Drawn>, input: Option<&Input>) {
    with(|state| {
        if let Some(drawn) = drawn
            && let Some((text, place)) = drawn.marked(input)
        {
            let clip = drawn.clip.unwrap_or(place);
            parts::composition(state, field, (text, &drawn.text), place, &clip);
        }
        for asker in [Asker::Uikit, Asker::Gpui] {
            let Some(mut ask) = state.slot(asker).take() else {
                continue;
            };
            if ask.field == field {
                ask.look(drawn);
                state.weigh(ask, tap::now());
            } else {
                *state.slot(asker) = Some(ask);
            }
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

    /// The last question of UIKit, or of GPUI, which asks on every frame.
    fn slot(&mut self, asker: Asker) -> &mut Option<Ask> {
        match asker {
            Asker::Uikit => &mut self.ask,
            Asker::Gpui => &mut self.caret,
        }
    }

    /// Records `ask` once its places agree, or once they had time to.
    fn weigh(&mut self, mut ask: Ask, now: Instant) {
        let event = ask.event(self.scale);
        let agrees = ask.agrees(&event, self.cell_size().map(|cell| cell.w));
        let places_candidates = ask.asked_by == Asker::Uikit;
        let ripe = ask
            .since
            .is_some_and(|since| now.duration_since(since) >= SETTLE);
        if ripe && ask.agreed && !agrees {
            if places_candidates {
                self.place_is(Some("old"));
            }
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
            if places_candidates {
                self.place_is(Some("current"));
            }
        }
        let slot = self.slot(ask.asked_by);
        *slot = Some(ask);
    }

    /// A question still open after [`SETTLE`] is recorded as it stands.
    pub(super) fn settle_place(&mut self, now: Instant) {
        for asker in [Asker::Uikit, Asker::Gpui] {
            if let Some(ask) = self.slot(asker).take() {
                self.weigh(ask, now);
            }
        }
    }

    /// The marked text changed or went: its old place means nothing now.
    pub(super) fn forget_place(&mut self, field: Field) {
        if self.ask.as_ref().is_some_and(|ask| ask.field == field) {
            self.ask = None;
            self.place_is(None);
        }
        self.caret.take_if(|ask| ask.field == field);
    }
}
