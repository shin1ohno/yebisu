//! Where the card goes: along the top or the bottom edge, beside nothing it
//! would push away, and never over the row where text is composed.

/// The least height at which the card is worth reading; under it, a pill.
pub(super) const LEAST: f32 = 220.;
pub(super) const PILL: f32 = 44.;
/// Clear space around the row: the caret above, and below it the first line
/// of the candidate window UIKit draws there.
const ABOVE_ROW: f32 = 8.;
const BELOW_ROW: f32 = 52.;
/// The share of the free height the card takes at most, so the terminal
/// stays in view.
const SHARE: f32 = 0.55;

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub(super) edge: Edge,
    pub(super) pill: bool,
    pub(super) max_height: f32,
}

/// Places the card in `area`, the part of the window no keyboard and no
/// system bar covers. It stays at `edge` unless the composed `row` needs that
/// room; with room at neither edge it shrinks to a pill.
pub(super) fn place(area: Span, row: Option<Span>, edge: Edge, pill: bool) -> Placed {
    let room = |edge: Edge| match (row, edge) {
        (None, _) => area.height(),
        (Some(row), Edge::Top) => Span {
            top: area.top,
            bottom: (row.top - ABOVE_ROW).min(area.bottom),
        }
        .height(),
        (Some(row), Edge::Bottom) => Span {
            top: (row.bottom + BELOW_ROW).max(area.top),
            bottom: area.bottom,
        }
        .height(),
    };
    let at = |wanted: f32| {
        [edge, edge.other()]
            .into_iter()
            .find(|edge| room(*edge) >= wanted)
    };
    let most = (area.height() * SHARE).max(LEAST);
    match at(LEAST).filter(|_| !pill) {
        Some(edge) => Placed {
            edge,
            pill: false,
            max_height: room(edge).min(most),
        },
        None => Placed {
            edge: at(PILL).unwrap_or(edge),
            pill: true,
            max_height: PILL,
        },
    }
}

#[cfg(test)]
#[path = "view_place_tests.rs"]
mod tests;
