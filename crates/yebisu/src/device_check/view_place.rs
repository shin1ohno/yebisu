//! Where the card goes: along the top or the bottom edge, beside nothing it
//! would push away, clear of the row where text is composed and of the parts that
//! the gesture is about. Over them it lies only when the owner opens it there.

/// The least height at which the card is worth reading; under it, a pill.
pub(super) const LEAST: f32 = 220.;
pub(super) const PILL: f32 = 44.;
/// Clear space around the row: the caret above, and below it the first line
/// of the candidate window UIKit draws there.
const ABOVE_ROW: f32 = 8.;
const BELOW_ROW: f32 = 52.;
/// Clear space around a part.
const BESIDE_PART: f32 = 8.;
/// The share of the free height the card takes at most, so the terminal
/// stays in view.
const SHARE: f32 = 0.55;
/// Above a docked keyboard that share would hold little more than the buttons,
/// which take two rows in a narrow window.
const ENOUGH: f32 = 300.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Edge {
    Top,
    #[default]
    Bottom,
}

impl Edge {
    pub(super) fn other(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }
}

/// Where the card lies between the window's sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Side {
    #[default]
    Middle,
    Left,
    Right,
}

/// A span of the window from top to bottom, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub(super) top: f32,
    pub(super) bottom: f32,
}

impl Span {
    fn height(self) -> f32 {
        (self.bottom - self.top).max(0.)
    }
}

/// A rectangle of the window, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    pub(super) left: f32,
    pub(super) right: f32,
    pub(super) span: Span,
}

/// What the card must leave free.
#[derive(Clone, Debug, Default)]
pub(super) struct Clear {
    /// The row where text is composed.
    pub(super) row: Option<Span>,
    /// The parts that the gesture is about.
    pub(super) parts: Vec<Area>,
    /// A floating keyboard. It lies over the card, not under it.
    pub(super) keyboard: Option<Area>,
}

/// How the owner left the card, or where it had to go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wish {
    pub(super) edge: Edge,
    pub(super) side: Side,
    pub(super) pill: bool,
}

/// How wide the card and its pill are in this window.
#[derive(Clone, Copy, Debug)]
pub(super) struct Widths {
    pub(super) card: f32,
    pub(super) pill: f32,
    /// A strip that says what comes next, with its height; it takes the place of the
    /// pill where it has room.
    pub(super) strip: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    /// The edge of `span` at which it lies.
    pub(super) edge: Edge,
    pub(super) side: Side,
    pub(super) pill: bool,
    pub(super) left: f32,
    pub(super) width: f32,
    /// The free span it lies in.
    pub(super) span: Span,
    pub(super) max_height: f32,
}

/// Places the card in `area`, the part of the window no keyboard and no
/// system bar covers. It stays where it is unless what has to be `clear` needs
/// that room; without room anywhere it shrinks to a pill.
pub(super) fn place(area: Area, clear: &Clear, wish: Wish, widths: Widths) -> Placed {
    let most = (area.span.height() * SHARE).max(ENOUGH);
    let card = (!wish.pill)
        .then(|| find(area, clear, wish, widths.card, LEAST))
        .flatten();
    if let Some(placed) = card {
        return Placed {
            max_height: placed.span.height().min(most),
            ..placed
        };
    }
    let row_only = Clear {
        parts: Vec::new(),
        ..clear.clone()
    };
    let strip = widths.strip.and_then(|(width, height)| {
        let placed = find(area, clear, wish, width, height)?;
        Some(Placed {
            pill: true,
            max_height: height,
            ..placed
        })
    });
    if let Some(strip) = strip {
        return strip;
    }
    let pill = find(area, clear, wish, widths.pill, PILL)
        // A part that fills the window has no place beside it.
        .or_else(|| find(area, &row_only, wish, widths.pill, PILL));
    Placed {
        pill: true,
        max_height: PILL,
        ..pill.unwrap_or_else(|| at(area, area.span, wish, widths.pill, wish.side))
    }
}

/// The card as the owner opened it from a pill for which there was no room. What
/// the gesture looks at comes first even now, then the row; without a card the
/// owner could neither read on nor end the gesture.
pub(super) fn open(area: Area, clear: &Clear, wish: Wish, widths: Widths) -> Placed {
    let wish = Wish {
        pill: false,
        ..wish
    };
    let row = Clear {
        parts: Vec::new(),
        ..clear.clone()
    };
    let none = Clear {
        row: None,
        ..row.clone()
    };
    let places = [clear, &row, &none].map(|clear| place(area, clear, wish, widths));
    let open = places.into_iter().find(|placed| !placed.pill);
    open.unwrap_or_else(|| at(area, area.span, wish, widths.card, wish.side))
}

/// The first place with room for `height`: at the same side first, and there at
/// the same edge.
fn find(area: Area, clear: &Clear, wish: Wish, width: f32, height: f32) -> Option<Placed> {
    let sides = [wish.side, Side::Middle, Side::Right, Side::Left];
    sides.into_iter().find_map(|side| {
        let left = left_of(area, side, width);
        let beside = |part: &&Area| {
            part.left < left + width + BESIDE_PART && part.right > left - BESIDE_PART
        };
        let row = clear.row.map(|row| Span {
            top: row.top - ABOVE_ROW,
            bottom: row.bottom + BELOW_ROW,
        });
        let parts = clear.parts.iter().chain(&clear.keyboard);
        let parts = parts.filter(beside).map(|part| Span {
            top: part.span.top - BESIDE_PART,
            bottom: part.span.bottom + BESIDE_PART,
        });
        let mut free = gaps(area.span, row.into_iter().chain(parts).collect());
        if wish.edge == Edge::Bottom {
            free.reverse();
        }
        let gap = free.into_iter().find(|gap| gap.height() >= height)?;
        Some(at(area, gap, wish, width, side))
    })
}

fn left_of(area: Area, side: Side, width: f32) -> f32 {
    let spare = (area.right - area.left - width).max(0.);
    area.left
        + match side {
            Side::Left => 0.,
            Side::Middle => spare / 2.,
            Side::Right => spare,
        }
}

/// In `gap`, at the edge of the window that is nearer to it.
fn at(area: Area, gap: Span, wish: Wish, width: f32, side: Side) -> Placed {
    let (above, below) = (gap.top - area.span.top, area.span.bottom - gap.bottom);
    let edge = if above == below {
        wish.edge
    } else if above < below {
        Edge::Top
    } else {
        Edge::Bottom
    };
    Placed {
        edge,
        side,
        pill: false,
        left: left_of(area, side, width),
        width,
        span: gap,
        max_height: gap.height(),
    }
}

/// What `taken` leaves of `span`, from top to bottom.
fn gaps(span: Span, mut taken: Vec<Span>) -> Vec<Span> {
    taken.sort_by(|a, b| a.top.total_cmp(&b.top));
    let mut free = Vec::new();
    let mut top = span.top;
    for one in taken {
        free.push(Span {
            top,
            bottom: one.top.min(span.bottom),
        });
        top = top.max(one.bottom);
    }
    free.push(Span {
        top,
        bottom: span.bottom,
    });
    free
}

#[cfg(test)]
#[path = "view_place_tests.rs"]
mod tests;
