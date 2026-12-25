//! Cell geometry of a pane tree: one rect per leaf, the one-cell lines
//! between siblings, spatial neighbours and divider moves.
//!
//! The equal-weight case keeps the exact arithmetic of the flat two-pane
//! layout every earlier build drew (`herdr2_frame::panes::pane_rects`): each
//! child gets the same span, one line cell between neighbours, and the cells
//! left over stay blank after the last child.
use super::{Axis, Extent, Node, Path, room::room};
use crate::rect::PaneRect;
use std::ops::Range;

/// A direction on the screen, for focus and resize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Row,
            Self::Up | Self::Down => Axis::Column,
        }
    }

    fn forward(self) -> bool {
        matches!(self, Self::Right | Self::Down)
    }
}

/// The line between children `index` and `index + 1` of the split at `path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divider {
    pub path: Path,
    pub index: usize,
    /// The split's axis: a `Row` divider is a vertical line at column `at`.
    pub axis: Axis,
    pub at: u16,
    /// Where the line starts and how long it is, across the split.
    pub from: u16,
    pub len: u16,
    /// The leaves (in pane order) on each side of the line.
    pub before: Range<usize>,
    pub after: Range<usize>,
}

/// One layout of a tree in a `cols` x `rows` frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// One rect per leaf, in pane order.
    pub rects: Vec<PaneRect>,
    pub dividers: Vec<Divider>,
    /// False when some pane would get no cell at all: the frame then shows
    /// one pane (`rects` are then all the whole frame).
    pub fits: bool,
}

fn whole(cols: u16, rows: u16) -> PaneRect {
    PaneRect {
        x: 0,
        y: 0,
        cols: cols.max(1),
        rows: rows.max(1),
    }
}

/// The span of each child along its parent's axis, or `None` when one would
/// get no cell. `cell` is the size of a cell along the axis, in points, for
/// children sized in points.
fn spans(children: &[super::Child], span: u16, cell: Option<f32>) -> Option<Vec<u16>> {
    let n = children.len();
    let avail = usize::from(span).checked_sub(n.saturating_sub(1))?;
    if avail < n {
        return None;
    }
    let equal = children
        .windows(2)
        .all(|pair| pair[0].extent == pair[1].extent)
        && matches!(children.first().map(|c| c.extent), Some(Extent::Weight(_)));
    if equal {
        let each = u16::try_from(avail / n).ok()?;
        return Some(vec![each; n]);
    }
    let fixed = |extent: Extent| match (extent, cell) {
        (Extent::Pixels(px), Some(cell)) if cell > 0.0 => {
            // A size over the frame is as good as one just over it, and the
            // sum of a few of those cannot overflow.
            Some(((((px as f32) / cell).round().max(1.0)) as usize).min(avail + 1))
        }
        _ => None,
    };
    let fixed_total: usize = children.iter().filter_map(|c| fixed(c.extent)).sum();
    let weighted = children
        .iter()
        .filter(|c| fixed(c.extent).is_none())
        .count();
    // Fixed children that leave no room for the others share by size.
    let use_fixed = fixed_total + weighted <= avail && weighted > 0;
    let raw = |extent: Extent| match extent {
        Extent::Weight(w) => w,
        Extent::Pixels(px) if !use_fixed => px,
        Extent::Pixels(_) => 1.0,
    };
    // Shares near the end of the number range would overflow below; usual
    // ones keep their exact values, so no layout moves by a cell.
    let largest = children.iter().map(|c| raw(c.extent)).fold(1.0, f64::max);
    let scale = if largest > 1e15 { largest } else { 1.0 };
    let weight = |extent: Extent| raw(extent) / scale;
    let rest = if use_fixed {
        avail - fixed_total
    } else {
        avail
    };
    let total: f64 = children
        .iter()
        .filter(|c| !use_fixed || fixed(c.extent).is_none())
        .map(|c| weight(c.extent))
        .sum();
    let mut out = Vec::with_capacity(n);
    let mut given = 0usize;
    let mut last_weighted = None;
    for (index, child) in children.iter().enumerate() {
        let cells = match fixed(child.extent).filter(|_| use_fixed) {
            Some(cells) => cells,
            None => {
                last_weighted = Some(index);
                ((rest as f64) * weight(child.extent) / total).floor() as usize
            }
        };
        given += cells;
        out.push(cells);
    }
    if let Some(index) = last_weighted {
        out[index] += avail.saturating_sub(given);
    }
    if out.contains(&0) {
        return None;
    }
    out.into_iter()
        .map(|cells| u16::try_from(cells).ok())
        .collect()
}

/// Lays `root` out in a `cols` x `rows` frame. `cell` is a cell's width and
/// height in points, used only for children sized in points.
pub fn layout(root: &Node, cols: u16, rows: u16, cell: Option<(f32, f32)>) -> Layout {
    let frame = whole(cols, rows);
    let count = root.terminals().len();
    let mut rects = Vec::with_capacity(count);
    let mut dividers = Vec::new();
    let mut pending = vec![(root, frame, Vec::new(), 0usize)];
    while let Some((node, rect, path, first)) = pending.pop() {
        let (axis, children) = match node {
            Node::Terminal { .. } => {
                rects.push(rect);
                continue;
            }
            Node::Split { axis, children, .. } => (*axis, children),
        };
        let row = axis == Axis::Row;
        let span = if row { rect.cols } else { rect.rows };
        let cell = cell.map(|(w, h)| if row { w } else { h });
        let Some(sizes) = spans(&room(children, span, cell), span, cell) else {
            return Layout {
                rects: vec![frame; count],
                dividers: Vec::new(),
                fits: false,
            };
        };
        let mut placed = Vec::with_capacity(children.len());
        let mut offset = if row { rect.x } else { rect.y };
        let mut leaf = first;
        for (index, (child, size)) in children.iter().zip(&sizes).enumerate() {
            let leaves = child.node.terminals().len();
            let child_rect = if row {
                PaneRect {
                    x: offset,
                    y: rect.y,
                    cols: *size,
                    rows: rect.rows,
                }
            } else {
                PaneRect {
                    x: rect.x,
                    y: offset,
                    cols: rect.cols,
                    rows: *size,
                }
            };
            let mut child_path = path.clone();
            child_path.push(index);
            placed.push((&child.node, child_rect, child_path, leaf, leaves));
            offset = offset.saturating_add(*size);
            if index + 1 < children.len() {
                let after = leaf + leaves;
                let next = children[index + 1].node.terminals().len();
                dividers.push(Divider {
                    path: path.clone(),
                    index,
                    axis,
                    at: offset,
                    from: if row { rect.y } else { rect.x },
                    len: if row { rect.rows } else { rect.cols },
                    before: leaf..after,
                    after: after..after + next,
                });
                offset = offset.saturating_add(1);
            }
            leaf += leaves;
        }
        for (child, child_rect, child_path, leaf, _) in placed.into_iter().rev() {
            pending.push((child, child_rect, child_path, leaf));
        }
    }
    Layout {
        rects,
        dividers,
        fits: true,
    }
}

/// How many panes a line across the tree meets at most: side by side
/// (`.0`) and stacked (`.1`). A flat row of N is `(N, 1)`.
pub fn across(root: &Node) -> (usize, usize) {
    // Post-order over an explicit stack: children's results first.
    let mut results: Vec<(usize, usize)> = Vec::new();
    let mut pending = vec![(root, false)];
    while let Some((node, done)) = pending.pop() {
        match node {
            Node::Terminal { .. } => results.push((1, 1)),
            Node::Split { children, .. } if !done => {
                pending.push((node, true));
                pending.extend(children.iter().map(|child| (&child.node, false)));
            }
            Node::Split { axis, children, .. } => {
                let parts = results.split_off(results.len().saturating_sub(children.len()));
                let (x, y) = match axis {
                    Axis::Row => (
                        parts.iter().map(|p| p.0).sum(),
                        parts.iter().map(|p| p.1).max().unwrap_or(1),
                    ),
                    Axis::Column => (
                        parts.iter().map(|p| p.0).max().unwrap_or(1),
                        parts.iter().map(|p| p.1).sum(),
                    ),
                };
                results.push((x, y));
            }
        }
    }
    results.pop().unwrap_or((1, 1))
}

fn overlap(a: (u16, u16), b: (u16, u16)) -> u32 {
    let start = a.0.max(b.0);
    let end = (a.0 + a.1).min(b.0 + b.1);
    u32::from(end.saturating_sub(start))
}

/// The pane `direction` of pane `focused`: the nearest one past its edge,
/// preferring panes beside it over panes only diagonal to it, then the
/// shortest distance, then pane order. `None` at the edge of the tab.
pub fn neighbour(rects: &[PaneRect], focused: usize, direction: Direction) -> Option<usize> {
    let from = rects.get(focused)?;
    rects
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != focused)
        .filter_map(|(index, rect)| {
            let (distance, span) = match direction {
                Direction::Right => (
                    rect.x.checked_sub(from.x + from.cols)?,
                    overlap((from.y, from.rows), (rect.y, rect.rows)),
                ),
                Direction::Left => (
                    from.x.checked_sub(rect.x + rect.cols)?,
                    overlap((from.y, from.rows), (rect.y, rect.rows)),
                ),
                Direction::Down => (
                    rect.y.checked_sub(from.y + from.rows)?,
                    overlap((from.x, from.cols), (rect.x, rect.cols)),
                ),
                Direction::Up => (
                    from.y.checked_sub(rect.y + rect.rows)?,
                    overlap((from.x, from.cols), (rect.x, rect.cols)),
                ),
            };
            Some(((span == 0, distance, index), index))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, index)| index)
}

/// The weights that put divider `divider`'s line at `at`, keeping at least
/// `least` cells on both sides of it. Every other child keeps its span.
pub fn drag(
    root: &Node,
    layout: &Layout,
    divider: &Divider,
    at: u16,
    least: u16,
) -> Option<Vec<f64>> {
    let Node::Split { children, axis, .. } = root.at(&divider.path)? else {
        return None;
    };
    let mut sizes = child_spans(children, *axis, layout, &divider.path)?;
    let (left, right) = (sizes[divider.index], sizes[divider.index + 1]);
    let start = divider.at.checked_sub(left)?;
    let least = least.max(1);
    let lowest = start.checked_add(least)?;
    let highest = (divider.at + 1 + right).checked_sub(least + 1)?;
    if lowest > highest {
        return None;
    }
    let at = at.clamp(lowest, highest);
    sizes[divider.index] = at - start;
    sizes[divider.index + 1] = left + right - (at - start);
    Some(sizes.into_iter().map(f64::from).collect())
}

/// The span each child of the split at `path` has in `layout`.
fn child_spans(
    children: &[super::Child],
    axis: Axis,
    layout: &Layout,
    path: &[usize],
) -> Option<Vec<u16>> {
    let mut lines = layout
        .dividers
        .iter()
        .filter(|divider| divider.path == path)
        .collect::<Vec<_>>();
    lines.sort_by_key(|divider| divider.index);
    if lines.len() + 1 != children.len() {
        return None;
    }
    // A child's leaves share its span: the first leaf's start to the
    // farthest end among them.
    let span = |range: Range<usize>| {
        let rects = layout.rects.get(range)?;
        let start = rects
            .iter()
            .map(|r| if axis == Axis::Row { r.x } else { r.y })
            .min()?;
        let end = rects
            .iter()
            .map(|r| {
                if axis == Axis::Row {
                    r.x + r.cols
                } else {
                    r.y + r.rows
                }
            })
            .max()?;
        Some(end - start)
    };
    let mut sizes = Vec::with_capacity(children.len());
    for divider in &lines {
        sizes.push(span(divider.before.clone())?);
    }
    sizes.push(span(lines.last()?.after.clone())?);
    Some(sizes)
}

/// Moves a line of pane `focused` by `cells` towards `direction`: its edge
/// on that side when it has one there, else its other edge (a pane at the
/// window's edge shrinks), each time in the innermost split along that
/// axis. The split's path and its new weights, or `None` when the pane has
/// no line along that axis or the line cannot move.
pub fn step(
    root: &Node,
    layout: &Layout,
    focused: usize,
    direction: Direction,
    cells: u16,
    least: u16,
) -> Option<(Path, Vec<f64>)> {
    let facing = |divider: &&Divider| {
        if direction.forward() {
            divider.before.contains(&focused)
        } else {
            divider.after.contains(&focused)
        }
    };
    let divider = layout
        .dividers
        .iter()
        .filter(|divider| divider.axis == direction.axis())
        .filter(|divider| divider.before.contains(&focused) || divider.after.contains(&focused))
        // The facing edge first, then the innermost split (longest path).
        .max_by_key(|divider| (facing(divider), divider.path.len()))?;
    // The line moves towards `direction`.
    let at = if direction.forward() {
        divider.at.saturating_add(cells)
    } else {
        divider.at.saturating_sub(cells)
    };
    let weights = drag(root, layout, divider, at, least)?;
    Some((divider.path.clone(), weights))
}
