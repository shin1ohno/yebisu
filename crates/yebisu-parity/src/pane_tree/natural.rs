//! A tree laid out from the size each pane has, instead of from a frame the
//! panes share: how a tab looks where another screen gave them their sizes.
use super::{Axis, Divider, Layout, Node, Path};
use crate::rect::PaneRect;

/// The largest frame made, in cells on each side. Sizes come from hosts, so
/// a tab past it has no such layout.
pub const NATURAL_CELLS: u16 = 1_000;
/// The deepest tree laid out this way; the walks here use the call stack.
const DEPTH: usize = 64;

/// The frame every pane fits in at its own size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Natural {
    /// The place of each pane, as large as the pane is, and the lines
    /// between them.
    pub layout: Layout,
    pub cols: u16,
    pub rows: u16,
}

/// Lays `root` out with its panes at `sizes` (columns and rows, in pane
/// order) and one line cell between neighbours. A pane smaller than its
/// neighbours leaves the rest of its place blank. `None` when a size is
/// missing or zero, or the frame would be too large.
pub fn natural(root: &Node, sizes: &[(u16, u16)]) -> Option<Natural> {
    if !root.valid() || root.depth() > DEPTH || root.terminals().len() != sizes.len() {
        return None;
    }
    let mut layout = Layout {
        rects: Vec::with_capacity(sizes.len()),
        dividers: Vec::new(),
        fits: true,
    };
    let frame = measure(root, &mut sizes.iter())?;
    let mut leaves = sizes.iter();
    place(root, (0, 0), &Vec::new(), &mut leaves, &mut layout)?;
    Some(Natural {
        layout,
        cols: frame.0,
        rows: frame.1,
    })
}

/// The cells `node` needs: its children and the lines between them along its
/// axis, its largest child across it.
fn measure<'a>(
    node: &Node,
    sizes: &mut impl Iterator<Item = &'a (u16, u16)>,
) -> Option<(u16, u16)> {
    let (axis, children) = match node {
        Node::Terminal { .. } => {
            let (cols, rows) = *sizes.next()?;
            return bounded((cols, rows)).filter(|_| cols > 0 && rows > 0);
        }
        Node::Split { axis, children, .. } => (*axis, children),
    };
    let lines = u16::try_from(children.len().saturating_sub(1)).ok()?;
    let mut along = lines;
    let mut across = 0;
    for child in children {
        let (cols, rows) = measure(&child.node, sizes)?;
        let (a, b) = if axis == Axis::Row {
            (cols, rows)
        } else {
            (rows, cols)
        };
        along = along.checked_add(a)?;
        across = across.max(b);
    }
    bounded(if axis == Axis::Row {
        (along, across)
    } else {
        (across, along)
    })
}

fn bounded(size: (u16, u16)) -> Option<(u16, u16)> {
    (size.0 <= NATURAL_CELLS && size.1 <= NATURAL_CELLS).then_some(size)
}

/// Puts `node` at `(x, y)`.
fn place<'a>(
    node: &Node,
    (x, y): (u16, u16),
    path: &Path,
    sizes: &mut (impl Iterator<Item = &'a (u16, u16)> + Clone),
    layout: &mut Layout,
) -> Option<()> {
    let (axis, children) = match node {
        Node::Terminal { .. } => {
            let (cols, rows) = *sizes.next()?;
            layout.rects.push(PaneRect { x, y, cols, rows });
            return Some(());
        }
        Node::Split { axis, children, .. } => (*axis, children),
    };
    let row = axis == Axis::Row;
    let whole = measure(node, &mut sizes.clone())?;
    let mut offset = if row { x } else { y };
    for (index, child) in children.iter().enumerate() {
        let size = measure(&child.node, &mut sizes.clone())?;
        let first = layout.rects.len();
        let mut below = path.clone();
        below.push(index);
        let at = if row { (offset, y) } else { (x, offset) };
        // The line before this child, with the leaves on both of its sides.
        if index > 0 {
            let previous = children[index - 1].node.terminals().len();
            layout.dividers.push(Divider {
                path: path.clone(),
                index: index - 1,
                axis,
                at: offset - 1,
                from: if row { y } else { x },
                len: if row { whole.1 } else { whole.0 },
                before: first - previous..first,
                after: first..first + child.node.terminals().len(),
            });
        }
        place(&child.node, at, &below, sizes, layout)?;
        offset += if row { size.0 } else { size.1 } + 1;
    }
    Some(())
}
