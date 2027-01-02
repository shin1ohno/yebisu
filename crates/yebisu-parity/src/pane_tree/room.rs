//! Room for the weighted children beside children sized in points (#1807).
//!
//! A shared layout can hold a size in points that is larger than the split
//! it is in: a desktop pane in a narrow iPad window, or a width that became
//! a height. Drawn as it is, the other children would get no cell and the
//! whole tab would fall back to one pane. The document is not changed.
use super::{Child, Extent, Node};
use std::borrow::Cow;

/// The points a weighted child keeps, when the split has that much for
/// each: the width under which yebisu draws one pane alone (the least
/// height is smaller, so it holds for a column too).
const KEPT: f32 = 280.0;

/// `children` with their sizes in points cut so that every weighted child
/// keeps `KEPT` points or its equal share, whichever is less. The largest
/// ones give way first; children that fit are returned as they are.
pub(super) fn room(children: &[Child], span: u16, cell: Option<f32>) -> Cow<'_, [Child]> {
    let whole = Cow::Borrowed(children);
    let Some(cell) = cell.filter(|cell| *cell > 0.0) else {
        return whole;
    };
    let count = children.len();
    let Some(avail) = usize::from(span).checked_sub(count.saturating_sub(1)) else {
        return whole;
    };
    // The cells of a child sized in points, as `spans` counts them.
    let cells = |child: &Child| match child.extent {
        Extent::Pixels(px) => Some(((px as f32) / cell).round().max(1.0) as usize),
        Extent::Weight(_) => None,
    };
    let mut fixed = children.iter().filter_map(cells).collect::<Vec<_>>();
    let weighted = count - fixed.len();
    if fixed.is_empty() || weighted == 0 || avail < count {
        return whole;
    }
    let kept = ((KEPT / cell).ceil() as usize).clamp(1, avail / count);
    let mut left = avail - kept * weighted;
    if fixed.iter().fold(0usize, |sum, n| sum.saturating_add(*n)) <= left {
        return whole;
    }
    // From the smallest up: a child under the equal share of what is left
    // keeps its size, the first one over it sets the most any may have.
    fixed.sort_unstable();
    let mut most = usize::MAX;
    for (index, wanted) in fixed.iter().enumerate() {
        let share = left / (fixed.len() - index);
        if *wanted > share {
            most = share.max(1);
            break;
        }
        left -= wanted;
    }
    children
        .iter()
        .map(|child| Child {
            extent: match cells(child) {
                Some(cells) => Extent::Pixels(cells.min(most) as f64 * f64::from(cell)),
                None => child.extent,
            },
            // Only the extents are read from here.
            node: Node::leaf(""),
        })
        .collect()
}
