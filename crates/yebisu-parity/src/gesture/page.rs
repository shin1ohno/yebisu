//! The header swipe between the panes of a tab.
use super::track::Track;
use super::{LayoutDirection, Phase, Source, Step};

/// Sideways distance that turns the page (the compact pager's value).
const TURN_DISTANCE: f32 = 32.0;

/// Which pane a header swipe goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTurn {
    /// The next pane: a swipe to the left where text runs left to right.
    Next,
    /// The pane before.
    Previous,
}

/// Follows one header swipe and turns at most once for it.
// A finger turns at its lift, so that dragging back cancels. Nobody sees when
// a trackpad's fingers lift, so it turns on the way and its coast does nothing.
#[derive(Clone, Debug, Default)]
pub struct PageSwipe {
    track: Option<Track>,
}

impl PageSwipe {
    /// Takes one step over the header of a tab with `panes` panes.
    pub fn step(&mut self, panes: usize, dir: LayoutDirection, s: Step) -> Option<PageTurn> {
        if s.source == Source::Wheel {
            return None;
        }
        let track = self.track.as_mut().filter(|t| t.source == s.source);
        match s.phase {
            Phase::Started => self.track = Some(Track::begin(s)),
            Phase::Moved => track?.moved(s),
            Phase::Ended => track?.ended(s),
            Phase::Cancelled => {
                track?;
                self.reset();
            }
        }
        let lifted = s.phase == Phase::Ended;
        let turn =
            self.track
                .filter(|track| lifted || track.source == Source::Trackpad)
                .filter(|track| track.is_sideways() && track.x.abs() >= TURN_DISTANCE)
                .map(|track| match (track.x < 0.0, dir) {
                    (true, LayoutDirection::LeftToRight)
                    | (false, LayoutDirection::RightToLeft) => PageTurn::Next,
                    (false, LayoutDirection::LeftToRight)
                    | (true, LayoutDirection::RightToLeft) => PageTurn::Previous,
                });
        if lifted || turn.is_some() {
            self.reset();
        }
        turn.filter(|_| panes > 1)
    }

    /// Forgets the swipe under way; the rest of its steps do nothing.
    pub fn reset(&mut self) {
        self.track = None;
    }
}
