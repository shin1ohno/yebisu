//! What stands under the words of a docked card. Its answers do only while
//! the whole question has room beside them, or once it was read to its end.
//!
//! The card is laid out with its answers before the frame that draws it, as
//! high as it likes: nothing is estimated, and no answer shows for a frame
//! beside words that it pushes out of sight.
use super::{CardOf, buttons::left_out};
use crate::{
    app::Smoke,
    shell::{design::Design, style::metric, text_size::drawn},
};
use gpui::{AnyElement, App, AvailableSpace, Context, Window, px, size};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

/// What a docked card has where its answers belong.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Below {
    /// They stand there, unless the card itself leaves out lines.
    #[default]
    Answers,
    /// "Show all to answer": the dock can rise for it.
    Rest,
    /// The way on through words that scroll, in the room of the answers: they
    /// come there without moving a line.
    Turn(f32),
    /// Only its terminal: beside all of its answers no room is left here.
    Terminal,
}

/// The points of the words above and below what is on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Hidden {
    pub(super) above: f32,
    pub(super) below: f32,
}

/// How a card is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Look {
    /// With every line of its question.
    pub(super) expanded: bool,
    pub(super) below: Below,
    /// Its words have less room than they need.
    pub(super) hidden: Option<Hidden>,
    /// Only to measure: without the words that scroll.
    bare: bool,
}

impl Look {
    pub(super) fn of(expanded: bool) -> Self {
        Self {
            expanded,
            ..Self::default()
        }
    }

    pub(super) fn is_bare(self) -> bool {
        self.bare
    }
}

/// The height of the line that says how much of the words is out of sight.
pub(super) fn count_height() -> f32 {
    f32::from(drawn(20.))
}

/// The least of a longer question that is in sight beside its answers, or it
/// is read in its terminal.
const LEAST: f32 = 120.;
/// What rounding to pixels may add.
const SLACK: f32 = 0.5;

/// The height of `element` in `width` points when nothing limits it.
fn height(mut element: AnyElement, width: f32, window: &mut Window, cx: &mut App) -> f32 {
    let space = size(
        AvailableSpace::Definite(px(width)),
        AvailableSpace::MaxContent,
    );
    f32::from(element.layout_as_root(space, window, cx).height)
}

/// The room of the dock for its card: what it takes by itself, and once all of
/// a question was asked for. Under the software keyboard `up` nobody knows how
/// much that will be: it goes away then.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) width: f32,
    pub(super) closed: f32,
    pub(super) open: f32,
    pub(super) up: bool,
}

impl Smoke {
    /// How to draw the docked card, and notes whether its answers wait.
    pub(super) fn look(
        &mut self,
        card: &CardOf,
        design: &Design,
        room: Room,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Look {
        let expanded = self.shell.attention.expanded.contains(card.id());
        // Not of the height: what was read stays so when it changes.
        let mut print = DefaultHasher::new();
        let sizes = [room.width, f32::from(drawn(1000.))].map(f32::to_bits);
        (card.words(expanded), sizes).hash(&mut print);
        self.shell.attention.reads(card.id(), print.finish());
        let look = self.fits(card, design, room, window, cx);
        self.shell.attention.reading.below = look.below;
        look
    }

    fn fits(
        &mut self,
        card: &CardOf,
        design: &Design,
        room: Room,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Look {
        let width = room.width;
        let expanded = self.shell.attention.expanded.contains(card.id());
        let now = Look::of(expanded);
        if design.cut_answers {
            return now;
        }
        let mut of = |look: Look| {
            let card = self.card(card, design, (width, look), cx);
            height(card, width, window, cx)
        };
        let asks = card.to.ask.as_ref();
        let asks = asks.is_some_and(|ask| !ask.choices.is_empty() && !ask.is_partial());
        if !design.answer_on_card || !asks {
            // Nothing waits for its end, but it says what is out of sight.
            let whole = of(now);
            if whole <= room.closed + SLACK {
                return now;
            }
            let over = whole + count_height() + metric::TIGHT_GAP - room.closed;
            let reading = &mut self.shell.attention.reading;
            return Look {
                hidden: Some(reading.look(over)),
                ..now
            };
        }
        let cut = !expanded && left_out(&card.to, design, super::inbox::card_room(width), false);
        if !expanded && !cut && of(now) <= room.closed + SLACK {
            return now;
        }
        let rest = Look {
            below: Below::Rest,
            ..now
        };
        if room.up && !expanded {
            return rest;
        }
        let whole = of(Look::of(true));
        if whole <= room.open + SLACK {
            return if expanded { now } else { rest };
        }
        // All but the words, and how much of these is in sight beside it.
        let bare = of(Look {
            hidden: Some(Hidden::default()),
            bare: true,
            ..Look::of(true)
        });
        let words = whole - (bare - count_height() - metric::TIGHT_GAP);
        let sight = room.open - bare;
        if sight < words.min(LEAST) {
            return match room.up {
                true => rest,
                false => Look {
                    below: Below::Terminal,
                    ..now
                },
            };
        }
        if !expanded {
            return rest;
        }
        let inner = super::inbox::card_room(width);
        let answers = self.answer_row(card, design, (inner, now), cx);
        let answers = answers.map_or(0., |row| height(row, inner, window, cx));
        let reading = &mut self.shell.attention.reading;
        let hidden = reading.look(words - sight);
        Look {
            below: match reading.is_read {
                true => Below::Answers,
                false => Below::Turn(answers),
            },
            hidden: Some(hidden),
            ..now
        }
    }
}
