//! What a finger means on a picture made for a mouse. Only the regions of the
//! picture decide, so nothing waits for the host.
//!
//! What the regions of herdr-app 0.1.21 look like, and why the rules are as
//! they are: the root of the window, every dock and every bar register raw
//! presses, so "nothing was hit" never happens literally. Such a region is
//! *ground* here: it hears presses, has no look of its own under a pointer and
//! has something else to press inside it. An open popup lies on a ground as
//! large as the window that closes it, and its own body is ground too.

use yebisu_scene_wire::{Area, Kinds, Notes, Region};

/// The size below which a control is hard to hit, in points. A finger covers
/// about this much.
pub const FINGER: f32 = 44.0;
/// How far a tap may miss a control that is large enough.
const MARGIN: f32 = 8.0;
/// Thinner things are dividers and handles, which a tap does not mean.
const MIN_TARGET: f32 = 8.0;
/// Something to press that is this thin is a handle to drag: a divider, the
/// track of a slider, a resize edge.
const HANDLE: f32 = 20.0;
/// A pressable row this much of its scroll container's width is a row of a
/// list, however thin, and not a handle.
const ROW: f32 = 0.75;
/// How many times longer than thick a divider or a track is.
const LONG: f32 = 3.0;
/// How far inside a control a corrected tap lands.
const INSET: f32 = 2.0;
/// Controls looked at per tap. The host decides how many there are, and each
/// costs a walk over all of them on the UI thread.
const MAX_LOOKS: usize = 32;

/// Logical points of the remote window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Where a tap goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tap {
    pub at: Point,
    /// The region it was moved to, by place in [`Notes::regions`]. `None` when
    /// it stays where the finger was.
    pub moved_to: Option<usize>,
}

/// What a finger does when it moves at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pan {
    /// Send `scroll`. A finger that rests before it moves drags instead: send
    /// `press`, `move` and `release`, wherever it is.
    Scroll,
    /// Send `press` at `from` once the finger has moved, then `move` and
    /// `release`. `from` is on the handle even where the finger just missed
    /// it. A finger that did not move was a [`tap`].
    Drag { from: Point },
}

const PRESSABLE: Kinds = Kinds(Kinds::CLICK.0 | Kinds::PRESS.0 | Kinds::DRAG.0);
const SCROLLABLE: Kinds = Kinds(Kinds::SCROLL.0 | Kinds::WHEEL.0);

/// Moves a tap that hit no control to the control the finger most likely
/// meant. A tap that did hit one is never moved, not even to a smaller one
/// beside it.
///
/// Every control counts as at least [`FINGER`] points wide and high, and one
/// that is large enough as 8 points larger. Where several reach the finger, the
/// one it is deepest in wins, so a small one wins against a large neighbour.
pub fn tap(notes: &Notes, scale: f32, at: Point) -> Tap {
    let map = Map { notes, scale };
    let stay = Tap { at, moved_to: None };
    let hit = map.topmost(at, PRESSABLE);
    let real = at.x.is_finite() && at.y.is_finite();
    if !real || hit.is_some_and(|hit| !map.is_ground(hit)) {
        return stay;
    }
    let mut near: Vec<(f32, usize, Point)> = map
        .regions(PRESSABLE)
        .filter_map(|(index, region)| {
            let (miss, spot) = map.spot(region, at)?;
            Some((miss, index, spot))
        })
        .collect();
    // On a tie the one painted later, which is on top.
    near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
    let meant = near.into_iter().take(MAX_LOOKS).find(|(_, index, spot)| {
        map.topmost(*spot, PRESSABLE) == Some(*index)
            && !map.is_ground(*index)
            && !map.is_walled_off(*index, at)
    });
    meant.map_or(stay, |(_, index, at)| Tap {
        at,
        moved_to: Some(index),
    })
}

/// Whether a finger that moves at once from `start` scrolls or drags.
///
/// The mods of the gallery make sliders, boards and dividers from raw presses
/// and moves, so [`Kinds::DRAG`] alone would miss nearly all of them:
///
/// - A divider or a track drags, also when the finger lands up to 8 points
///   beside it; Herdr's dividers are 6 points thick.
/// - Where nothing under the finger scrolls, a region with raw presses drags
///   unless it is ground.
/// - Inside something that scrolls, only a handle that is no row of the list
///   drags.
///
/// Whatever is unclear scrolls: a list that cannot be scrolled is worse than a
/// drag that needs a short rest first.
pub fn pan(notes: &Notes, scale: f32, start: Point) -> Pan {
    let map = Map { notes, scale };
    let under = map.topmost(start, PRESSABLE);
    if under.is_some_and(|index| map.drags(index, start)) {
        return Pan::Drag { from: start };
    }
    let beside = map
        .regions(PRESSABLE)
        .rev()
        .filter_map(|(index, region)| Some((index, map.beside(region, start)?)))
        .take(MAX_LOOKS)
        .find(|(index, spot)| {
            map.topmost(*spot, PRESSABLE) == Some(*index) && map.drags(*index, *spot)
        });
    beside.map_or(Pan::Scroll, |(_, from)| Pan::Drag { from })
}

/// The regions of a picture, in points.
struct Map<'a> {
    notes: &'a Notes,
    scale: f32,
}

/// Edges in points: left, top, right, bottom.
type Edges = [f32; 4];

impl Map<'_> {
    fn edges(&self, area: Area) -> Edges {
        let [x, y, w, h] =
            [area.x, area.y, area.w, area.h].map(|side| f32::from(side) / self.scale);
        [x, y, x + w, y + h]
    }

    fn contains(&self, area: Area, at: Point) -> bool {
        let [left, top, right, bottom] = self.edges(area);
        at.x >= left && at.x < right && at.y >= top && at.y < bottom
    }

    fn regions(&self, kinds: Kinds) -> impl DoubleEndedIterator<Item = (usize, &Region)> {
        let regions = self.notes.regions.iter().enumerate();
        regions.filter(move |(_, region)| region.kinds.has_any(kinds))
    }

    /// The region painted last at a point.
    fn topmost(&self, at: Point, kinds: Kinds) -> Option<usize> {
        self.regions(kinds)
            .rev()
            .find(|(_, region)| self.contains(region.area, at))
            .map(|(index, _)| index)
    }

    /// Whether something else to press lies inside, painted above it.
    fn has_inner(&self, index: usize, region: &Region) -> bool {
        let own = pixels(region.area);
        self.regions(PRESSABLE)
            .skip_while(|(inner, _)| *inner <= index)
            .any(|(_, inner)| holds(region.area, inner.area) && pixels(inner.area) < own)
    }

    fn is_ground(&self, index: usize) -> bool {
        let Some(region) = self.notes.regions.get(index) else {
            return false;
        };
        let kinds = region.kinds;
        let control = Kinds::CLICK | Kinds::DRAG | Kinds::HOVER;
        // A terminal, or a text field with a button in it.
        let types = kinds.has_any(Kinds::FOCUS) && kinds.has_any(Kinds::WHEEL);
        !kinds.has_any(control) && !types && self.has_inner(index, region)
    }

    /// Whether the region belongs to a surface that the finger is outside of,
    /// such as a popup: a tap beside a popup closes it, and must not choose
    /// its nearest entry. A thin frame around one control is no such surface.
    fn is_walled_off(&self, index: usize, at: Point) -> bool {
        let Some(region) = self.notes.regions.get(index) else {
            return false;
        };
        let own = pixels(region.area);
        self.regions(PRESSABLE)
            .take_while(|(wall, _)| *wall < index)
            .any(|(_, wall)| {
                !self.contains(wall.area, at)
                    && holds(wall.area, region.area)
                    && pixels(wall.area) >= own * 2
            })
    }

    /// How far `at` misses the region, 1 being the farthest that counts, and
    /// where a corrected tap would land.
    fn spot(&self, region: &Region, at: Point) -> Option<(f32, Point)> {
        let [left, top, right, bottom] = self.edges(region.area);
        let (width, height) = (right - left, bottom - top);
        if width.min(height) < MIN_TARGET {
            return None;
        }
        let miss = |value: f32, low: f32, high: f32| {
            let slack = ((FINGER - (high - low)) / 2.0).max(MARGIN);
            (low - value).max(value - high).max(0.0) / slack
        };
        let miss = miss(at.x, left, right).max(miss(at.y, top, bottom));
        let inside = |value: f32, low: f32, high: f32| {
            let inset = INSET.min((high - low) / 2.0);
            value.max(low + inset).min(high - inset)
        };
        let spot = Point {
            x: inside(at.x, left, right),
            y: inside(at.y, top, bottom),
        };
        (miss <= 1.0).then_some((miss, spot))
    }

    /// The scroll container that holds the region, at the point.
    fn scroller_of(&self, index: usize, at: Point) -> Option<&Region> {
        let region = self.notes.regions.get(index)?;
        self.regions(SCROLLABLE)
            .take_while(|(scroller, _)| *scroller < index)
            .map(|(_, scroller)| scroller)
            .filter(|scroller| {
                self.contains(scroller.area, at) && holds(scroller.area, region.area)
            })
            .last()
    }

    /// Whether a finger that starts here and moves at once drags the region.
    fn drags(&self, index: usize, at: Point) -> bool {
        let Some(region) = self.notes.regions.get(index) else {
            return false;
        };
        let has = |kinds| region.kinds.has_any(kinds);
        let (clicks, drags) = (has(Kinds::CLICK), has(Kinds::DRAG));
        let (thickness, _) = self.thickness(region);
        let thin = thickness <= HANDLE;
        // A terminal, a text field, or a picture of a browser scrolls itself.
        if has(SCROLLABLE) && !drags {
            return false;
        }
        match self.scroller_of(index, at) {
            None => drags || (!clicks && (thin || !self.is_ground(index))),
            Some(_) if clicks => false,
            Some(scroller) => {
                let row = f32::from(region.area.w) >= f32::from(scroller.area.w) * ROW
                    && region.area.w > region.area.h;
                if drags { thin || !row } else { thin && !row }
            }
        }
    }

    /// The nearest point of a divider or track that `at` just misses.
    fn beside(&self, region: &Region, at: Point) -> Option<Point> {
        let (thickness, length) = self.thickness(region);
        if thickness > HANDLE || length < thickness * LONG {
            return None;
        }
        let [left, top, right, bottom] = self.edges(region.area);
        let spot = Point {
            x: middle_or(at.x, left, right),
            y: middle_or(at.y, top, bottom),
        };
        let near = |value: f32, low: f32, high: f32| (low - value).max(value - high) <= MARGIN;
        // Only sideways: past its ends there is something else.
        let along = if right - left > bottom - top {
            at.x >= left && at.x < right
        } else {
            at.y >= top && at.y < bottom
        };
        (along && near(at.x, left, right) && near(at.y, top, bottom)).then_some(spot)
    }

    /// The shorter and the longer side.
    fn thickness(&self, region: &Region) -> (f32, f32) {
        let [left, top, right, bottom] = self.edges(region.area);
        let (width, height) = (right - left, bottom - top);
        (width.min(height), width.max(height))
    }
}

/// `value` where it is inside, the middle where it is not.
fn middle_or(value: f32, low: f32, high: f32) -> f32 {
    if value >= low && value < high {
        value
    } else {
        (low + high) / 2.0
    }
}

fn pixels(area: Area) -> u64 {
    u64::from(area.w) * u64::from(area.h)
}

fn holds(outer: Area, inner: Area) -> bool {
    let (outer, inner) = (outer.rect(), inner.rect());
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}
