//! How a tab's panes share its area, as Herdr 1 lays them out.
use sheprd_client::protocol::SurfaceRect;

/// A divider stops here, so both sides keep some room.
const SHARES: std::ops::RangeInclusive<f32> = 0.1..=0.9;
/// How far one `pane.resize` moves a divider.
const STEP: f32 = 0.05;

pub(super) enum Node {
    Pane(String),
    Split {
        /// One above the other, rather than side by side.
        down: bool,
        /// The first one's part of the area.
        share: f32,
        both: Box<[Node; 2]>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            _ => return None,
        })
    }
    pub(super) fn vertical(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }
}

impl Node {
    pub(super) fn panes(&self) -> Vec<&str> {
        match self {
            Self::Pane(id) => vec![id],
            Self::Split { both, .. } => both.iter().flat_map(Self::panes).collect(),
        }
    }

    fn holds(&self, id: &str) -> bool {
        self.panes().contains(&id)
    }

    /// Puts `new` after `target`, which keeps half of its area.
    pub(super) fn split(&mut self, target: &str, new: &str, down: bool) -> bool {
        match self {
            Self::Pane(id) if id == target => {
                *self = Self::Split {
                    down,
                    share: 0.5,
                    both: Box::new([Self::Pane(id.clone()), Self::Pane(new.to_owned())]),
                };
                true
            }
            Self::Pane(_) => false,
            Self::Split { both, .. } => both.iter_mut().any(|one| one.split(target, new, down)),
        }
    }

    /// The tree without `id`: its neighbour takes the room. `None` when
    /// nothing is left.
    pub(super) fn without(self, id: &str) -> Option<Self> {
        match self {
            Self::Pane(own) => (own != id).then_some(Self::Pane(own)),
            Self::Split { down, share, both } => {
                let [first, second] = *both;
                match (first.without(id), second.without(id)) {
                    (Some(first), Some(second)) => Some(Self::Split {
                        down,
                        share,
                        both: Box::new([first, second]),
                    }),
                    (one, other) => one.or(other),
                }
            }
        }
    }

    pub(super) fn swap(&mut self, one: &str, other: &str) {
        match self {
            Self::Pane(id) if id == one => other.clone_into(id),
            Self::Pane(id) if id == other => one.clone_into(id),
            Self::Pane(_) => {}
            Self::Split { both, .. } => both.iter_mut().for_each(|node| node.swap(one, other)),
        }
    }

    /// Moves the divider nearest to `id` along `direction`; `false` when
    /// there is none.
    pub(super) fn resize(&mut self, id: &str, direction: Direction) -> bool {
        let Self::Split { down, share, both } = self else {
            return false;
        };
        let Some(inner) = both.iter_mut().find(|node| node.holds(id)) else {
            return false;
        };
        if inner.resize(id, direction) {
            return true;
        }
        if *down != direction.vertical() {
            return false;
        }
        let step = match direction {
            Direction::Right | Direction::Down => STEP,
            Direction::Left | Direction::Up => -STEP,
        };
        *share = (*share + step).clamp(*SHARES.start(), *SHARES.end());
        true
    }

    /// Every pane's area within `area`, in tree order. The first one of a
    /// split takes the rounded half.
    pub(super) fn areas(&self, area: SurfaceRect) -> Vec<(&str, SurfaceRect)> {
        match self {
            Self::Pane(id) => vec![(id, area)],
            Self::Split { down, share, both } => {
                let extent = if *down { area.height } else { area.width };
                let first = (f32::from(extent) * share).round() as u16;
                let (mut one, mut other) = (area, area);
                if *down {
                    one.height = first;
                    other.y += first;
                    other.height -= first;
                } else {
                    one.width = first;
                    other.x += first;
                    other.width -= first;
                }
                let mut areas = both[0].areas(one);
                areas.extend(both[1].areas(other));
                areas
            }
        }
    }

    /// The pane next to `id` on that side, the one that shares most of the
    /// edge.
    pub(super) fn neighbour(&self, id: &str, direction: Direction) -> Option<String> {
        const CANVAS: SurfaceRect = SurfaceRect {
            x: 0,
            y: 0,
            width: 4096,
            height: 4096,
        };
        let areas = self.areas(CANVAS);
        let (_, from) = areas.iter().find(|(pane, _)| *pane == id)?;
        let touches = |to: &SurfaceRect| match direction {
            Direction::Left => to.x + to.width == from.x,
            Direction::Right => from.x + from.width == to.x,
            Direction::Up => to.y + to.height == from.y,
            Direction::Down => from.y + from.height == to.y,
        };
        let shared = |to: &SurfaceRect| {
            let common = |a: u16, along: u16, b: u16, blong: u16| {
                (a + along).min(b + blong).saturating_sub(a.max(b))
            };
            if direction.vertical() {
                common(from.x, from.width, to.x, to.width)
            } else {
                common(from.y, from.height, to.y, to.height)
            }
        };
        // The last of equal ones wins, so the search runs from the end: it
        // is the first, the upper or left one.
        (areas.iter().rev())
            .filter(|(_, to)| touches(to) && shared(to) > 0)
            .max_by_key(|(_, to)| shared(to))
            .map(|(pane, _)| (*pane).to_owned())
    }
}
