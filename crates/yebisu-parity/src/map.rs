//! The map of a tab: a small drawing of where its panes are.
//!
//! The same map serves the tab strip (24 x 16 points) and the pane map sheet.
//! It is made from the tab's own tree (Herdr 2) or from the cell rects the
//! daemon drew (Herdr 1). A layout that is not known is shown as a count and
//! never made up.
use crate::pane_tree::{Extent, Node, layout};
use crate::rect::PaneRect;

mod mark;
pub use mark::Mark;

/// The most panes a map draws; a tab with more shows a count.
pub const MAP_PANES: usize = 64;

/// How many marks the spoken text names before it counts the rest.
const SPOKEN_MARKS: usize = 6;

/// The cells of the fine frame a tree is laid out in, on each axis.
const GRID: u16 = 10_000;

/// Where the panes of a tab are, in pane order.
#[derive(Clone, Copy, Debug)]
pub enum MapSource<'a> {
    /// A Herdr 2 tab.
    Tree {
        /// The tab's rows and columns.
        root: &'a Node,
        /// The tab's width and height on the screen in points, when known.
        /// Only panes with a fixed size in points need it.
        real: Option<(f32, f32)>,
        /// The place of the focused pane in pane order.
        focused: usize,
        /// One pane covers the others on the screen.
        zoomed: bool,
    },
    /// A Herdr 1 tab: pane ids and the cell rects the daemon sent for them.
    /// The frame of a zoomed tab holds one pane only, so for such a tab use
    /// the rects that `LayoutMemory` kept.
    Rects {
        /// Each pane's id and cells, in pane order.
        panes: &'a [(String, PaneRect)],
        /// The place of the focused pane in `panes`.
        focused: usize,
        /// One pane covers the others on the screen.
        zoomed: bool,
    },
    /// A protected document tab, or a Herdr 1 tab that was never drawn.
    Unknown {
        /// The id of each pane.
        panes: &'a [String],
    },
}

/// The size of a map, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapSpec {
    /// The width of the whole map.
    pub width: f32,
    /// The height of the whole map.
    pub height: f32,
    /// The space between two panes.
    pub gap: f32,
    /// The least width and height of a pane; below it the map shows a count.
    pub least: f32,
}

impl MapSpec {
    /// The map before a tab's name.
    pub const MINI: Self = Self {
        width: 24.0,
        height: 16.0,
        gap: 1.0,
        least: 3.0,
    };

    fn usable(&self) -> bool {
        let size = |value: f32| value.is_finite() && value > 0.0;
        size(self.width) && size(self.height) && self.gap.is_finite() && self.gap >= 0.0
    }
}

/// One pane on a map, in points from the map's top left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct MapPane {
    /// The terminal's address (Herdr 2) or the pane id (Herdr 1).
    pub id: String,
    /// The pane's number in pane order, from 1.
    pub number: usize,
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The width.
    pub w: f32,
    /// The height.
    pub h: f32,
    /// The pane that has the keyboard on the screen.
    pub focused: bool,
    /// The status of its terminal.
    pub mark: Mark,
}

/// What a map shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawn {
    /// Every pane, in pane order.
    Panes(Vec<MapPane>),
    /// The panes do not fit, so the map is a count.
    TooMany {
        /// How many panes the tab has.
        count: usize,
        /// The most urgent mark among them.
        mark: Mark,
    },
    /// The layout is not known.
    Unknown {
        /// How many panes the tab has.
        count: usize,
        /// The most urgent mark among them.
        mark: Mark,
    },
}

/// The map of one tab.
#[derive(Clone, Debug, PartialEq)]
pub struct TabMap {
    /// What to draw.
    pub drawn: Drawn,
    /// One pane, the focused one, covers the others on the screen.
    pub zoomed: bool,
    /// The width and height of the map.
    size: (f32, f32),
    /// How far beside and how far above or below a pane a tap still hits it.
    reach: (f32, f32),
}

impl TabMap {
    /// How many panes the tab has, drawn or only counted.
    pub fn panes(&self) -> usize {
        match &self.drawn {
            Drawn::Panes(panes) => panes.len(),
            Drawn::TooMany { count, .. } | Drawn::Unknown { count, .. } => *count,
        }
    }
}

/// Draws the map of a tab. `mark` gives the mark of a pane by its id.
pub fn tab_map(source: &MapSource<'_>, mark: &dyn Fn(&str) -> Mark, spec: MapSpec) -> TabMap {
    let (ids, rects, focused, zoomed) = match *source {
        MapSource::Tree {
            root,
            real,
            focused,
            zoomed,
        } => {
            let ids = root.terminals();
            let known = root.valid();
            let rects = known.then(|| tree_rects(root, ids.len(), real));
            (ids, rects, focused, zoomed)
        }
        MapSource::Rects {
            panes,
            focused,
            zoomed,
        } => {
            let ids = panes.iter().map(|(id, _)| id.as_str()).collect();
            let rects = if panes.len() > MAP_PANES {
                Some(None)
            } else {
                drawable(panes).then(|| Some(panes.iter().map(|(_, rect)| *rect).collect()))
            };
            (ids, rects, focused, zoomed)
        }
        MapSource::Unknown { panes } => {
            let ids = panes.iter().map(String::as_str).collect();
            (ids, None, usize::MAX, false)
        }
    };
    let count = ids.len();
    let urgent = || Mark::most_urgent(ids.iter().map(|id| mark(id)));
    // `None` is a layout that is not known, `Some(None)` one that does not fit.
    let Some(rects) = rects else {
        let mark = urgent();
        return TabMap {
            drawn: Drawn::Unknown { count, mark },
            zoomed,
            size: (0.0, 0.0),
            reach: (0.0, 0.0),
        };
    };
    let Some((boxes, reach)) = rects.and_then(|rects| place(&rects, spec)) else {
        let mark = urgent();
        return TabMap {
            drawn: Drawn::TooMany { count, mark },
            zoomed,
            size: (0.0, 0.0),
            reach: (0.0, 0.0),
        };
    };
    let panes = ids
        .iter()
        .zip(boxes)
        .enumerate()
        .map(|(index, (id, (x, y, w, h)))| MapPane {
            id: (*id).to_owned(),
            number: index + 1,
            x,
            y,
            w,
            h,
            focused: index == focused,
            mark: mark(id),
        })
        .collect();
    TabMap {
        drawn: Drawn::Panes(panes),
        zoomed,
        size: (spec.width, spec.height),
        reach,
    }
}

/// The pane at a point of the map. A point on the line between panes hits the
/// nearest one; a point outside the map or in a hole hits none.
pub fn pane_at(map: &TabMap, x: f32, y: f32) -> Option<&MapPane> {
    let Drawn::Panes(panes) = &map.drawn else {
        return None;
    };
    // Also false for a point that is not a number.
    if !((0.0..=map.size.0).contains(&x) && (0.0..=map.size.1).contains(&y)) {
        return None;
    }
    let away = |pane: &MapPane| {
        let dx = (pane.x - x).max(x - (pane.x + pane.w)).max(0.0);
        let dy = (pane.y - y).max(y - (pane.y + pane.h)).max(0.0);
        (dx <= map.reach.0 && dy <= map.reach.1).then(|| dx.hypot(dy))
    };
    panes
        .iter()
        .filter_map(|pane| Some((pane, away(pane)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(pane, _)| pane)
}

/// The map in words: "3 panes, pane 2 current, pane 3 needs you".
pub fn spoken(map: &TabMap) -> String {
    let counted = |count: usize| match count {
        0 => "No panes".to_owned(),
        1 => "1 pane".to_owned(),
        _ => format!("{count} panes"),
    };
    let some = |mark: Mark| mark.spoken().map(|words| format!("at least one {words}"));
    let mut parts = Vec::new();
    match &map.drawn {
        Drawn::TooMany { count, mark } => {
            parts.push(counted(*count));
            parts.extend(some(*mark));
        }
        Drawn::Unknown { count, mark } => {
            parts.push(counted(*count));
            if *count > 0 {
                parts.push("layout not shown".to_owned());
                parts.extend(some(*mark));
            }
        }
        Drawn::Panes(panes) => {
            parts.push(counted(panes.len()));
            if let [only] = panes.as_slice() {
                parts.extend(only.mark.spoken().map(str::to_owned));
                return parts.join(", ");
            }
            if let Some(pane) = panes.iter().find(|pane| pane.focused) {
                let zoomed = if map.zoomed { " and zoomed" } else { "" };
                parts.push(format!("pane {} current{zoomed}", pane.number));
            }
            let mut marked: Vec<(Mark, usize, &str)> = panes
                .iter()
                .filter_map(|pane| Some((pane.mark, pane.number, pane.mark.spoken()?)))
                .collect();
            marked.sort_by_key(|(mark, number, _)| (mark.rank(), *number));
            for (_, number, words) in marked.iter().take(SPOKEN_MARKS) {
                parts.push(format!("pane {number} {words}"));
            }
            if marked.len() > SPOKEN_MARKS {
                parts.push(format!("and {} more", marked.len() - SPOKEN_MARKS));
            }
        }
    }
    parts.join(", ")
}

/// True when `panes` can be one tab's layout: an id of its own and some cells
/// for each pane, and no cell in two panes.
pub(crate) fn drawable(panes: &[(String, PaneRect)]) -> bool {
    let shared = |a: &PaneRect, b: &PaneRect| {
        facing((a.x, a.cols), (b.x, b.cols)) && facing((a.y, a.rows), (b.y, b.rows))
    };
    !panes.is_empty()
        && panes.iter().enumerate().all(|(index, (id, rect))| {
            !id.is_empty()
                && rect.cols > 0
                && rect.rows > 0
                && !panes[index + 1..]
                    .iter()
                    .any(|(other, cells)| other == id || shared(rect, cells))
        })
}

/// True when two spans of cells, each a start and a length, share a cell.
fn facing(a: (u16, u16), b: (u16, u16)) -> bool {
    end(a.0, a.1) > u32::from(b.0) && end(b.0, b.1) > u32::from(a.0)
}

fn end(start: u16, length: u16) -> u32 {
    u32::from(start) + u32::from(length)
}

/// The tree's rects in the fine frame; `None` when they do not fit there.
fn tree_rects(root: &Node, count: usize, real: Option<(f32, f32)>) -> Option<Vec<PaneRect>> {
    if count > MAP_PANES {
        return None;
    }
    let (root, widest) = shared_by_size(root);
    // Sizes in points far past the tab's own size are not sizes: such a
    // child counts as one equal part, as one in a tab of unknown size does.
    let cell = real
        .filter(|(w, h)| w.is_finite() && h.is_finite() && *w >= 1.0 && *h >= 1.0)
        .filter(|(w, h)| widest <= f64::from(w.min(*h)) * 1_000.0)
        .map(|(w, h)| (w / f32::from(GRID), h / f32::from(GRID)));
    let laid = layout(&root, GRID, GRID, cell);
    laid.fits.then_some(laid.rects)
}

/// The tree with weights in each split whose children all have a size in
/// points: they share a split of any size by theirs. Also gives the largest
/// size in points that is left.
fn shared_by_size(root: &Node) -> (Node, f64) {
    let mut tree = root.clone();
    let mut widest = 0.0_f64;
    let mut pending = vec![&mut tree];
    while let Some(node) = pending.pop() {
        let Node::Split { children, .. } = node else {
            continue;
        };
        let all = children
            .iter()
            .all(|child| matches!(child.extent, Extent::Pixels(_)));
        for child in children {
            match child.extent {
                Extent::Pixels(points) if all => child.extent = Extent::Weight(points),
                Extent::Pixels(points) => widest = widest.max(points),
                Extent::Weight(_) => {}
            }
            pending.push(&mut child.node);
        }
    }
    (tree, widest)
}

/// `(x, y, w, h)` of a pane, in points.
type Placed = (f32, f32, f32, f32);

/// Scales cell rects to the map and leaves `gap` points between panes. Also
/// gives `TabMap::reach`: the gap, or a line of cells if that is wider. `None`
/// when a pane would be too small to see.
fn place(rects: &[PaneRect], spec: MapSpec) -> Option<(Vec<Placed>, (f32, f32))> {
    if !spec.usable() {
        return None;
    }
    // The panes' own bounds: cells left blank at an edge are not a pane.
    let left = rects.iter().map(|r| r.x).min()?;
    let top = rects.iter().map(|r| r.y).min()?;
    let right = rects.iter().map(|r| end(r.x, r.cols)).max()?;
    let bottom = rects.iter().map(|r| end(r.y, r.rows)).max()?;
    let across = spec.width / (right - u32::from(left)) as f32;
    let down = spec.height / (bottom - u32::from(top)) as f32;
    let mut boxes = Vec::with_capacity(rects.len());
    for rect in rects {
        let columns = (rect.x, rect.cols);
        let lines = (rect.y, rect.rows);
        let beside = rects.iter().filter(|r| facing(lines, (r.y, r.rows)));
        let (before, after) = insets(columns, beside.map(|r| (r.x, r.cols)), across, spec.gap);
        let stacked = rects.iter().filter(|r| facing(columns, (r.x, r.cols)));
        let (above, below) = insets(lines, stacked.map(|r| (r.y, r.rows)), down, spec.gap);
        let w = f32::from(rect.cols) * across - before - after;
        let h = f32::from(rect.rows) * down - above - below;
        // Also false for a `least` that is not a number.
        if !(w > 0.0 && h > 0.0 && w >= spec.least && h >= spec.least) {
            return None;
        }
        boxes.push((
            f32::from(rect.x - left) * across + before,
            f32::from(rect.y - top) * down + above,
            w,
            h,
        ));
    }
    Some((boxes, (spec.gap.max(across), spec.gap.max(down))))
}

/// What a pane gives up at its start and at its end so that `gap` points stay
/// free up to the nearest of `others`. Cells already between them count.
fn insets(
    own: (u16, u16),
    others: impl Iterator<Item = (u16, u16)>,
    scale: f32,
    gap: f32,
) -> (f32, f32) {
    let (mut before, mut after) = (None::<u32>, None::<u32>);
    let nearer = |old: Option<u32>, cells: u32| Some(old.map_or(cells, |old| old.min(cells)));
    for other in others {
        if let Some(cells) = u32::from(own.0).checked_sub(end(other.0, other.1)) {
            before = nearer(before, cells);
        }
        if let Some(cells) = u32::from(other.0).checked_sub(end(own.0, own.1)) {
            after = nearer(after, cells);
        }
    }
    let inset = |cells: Option<u32>| {
        cells.map_or(0.0, |cells| ((gap - cells as f32 * scale) / 2.0).max(0.0))
    };
    (inset(before), inset(after))
}
