//! How deep a view is drawn. GPUI lays out and paints an element inside its
//! parent's call, so every level takes stack, and the main thread of an iPad
//! app has 1 MiB. The wire accepts 256 levels, which take about 6 MiB in a
//! test build: the app would end with the view on the screen (issue 2154).
use super::scene::{Kind, SceneNode};

/// The levels of boxes drawn in each other. A deeper line that takes a tap
/// adds one, for what is in it.
pub(super) const LEVELS: usize = 48;

/// How a node below [`LEVELS`] is drawn in the last box that fits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Deep {
    /// Itself, and then what is in it: a text, a button, a picture.
    Shown,
    /// Only what is in it. An empty box would push the text away by its
    /// padding.
    Opened,
    /// With what is in it: a box around a text that takes the tap for it.
    Line,
}

/// The nodes that are drawn in `node`.
fn inner(node: &SceneNode) -> &[usize] {
    match node.kind {
        Kind::HoverCard => node.trigger.as_slice(),
        // Its name stands for all that is in it.
        Kind::Unknown(_) => &[],
        _ => &node.children,
    }
}

/// Makes `nodes`, a tree from `root` without a cycle, at most [`LEVELS`] deep
/// and keeps every text and every tap on one: what lies deeper is drawn in
/// the last box that fits, one below the other in reading order. A node keeps
/// its index, which names it in the events for the runner. Of lines in each
/// other the innermost takes the tap, as it does where all are drawn.
pub(super) fn flatten(nodes: &mut [SceneNode], root: usize) {
    let (levels, order) = levels(nodes, root);
    let deep = |index: usize| levels.get(index).is_some_and(|level| *level >= LEVELS);
    if !(0..nodes.len()).any(deep) {
        return;
    }
    let parts = parts(nodes, &order);
    let part = |index: usize| parts.get(index).copied().filter(|_| deep(index));
    let children = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            if part(index).is_some_and(|part| part != Deep::Line) {
                return Vec::new();
            }
            let mut flat = Vec::with_capacity(inner(node).len());
            let mut next = inner(node).iter().rev().copied().collect::<Vec<_>>();
            while let Some(child) = next.pop() {
                if part(child) != Some(Deep::Opened) {
                    flat.push(child);
                }
                if matches!(part(child), Some(Deep::Shown | Deep::Opened))
                    && let Some(child) = nodes.get(child)
                {
                    next.extend(inner(child).iter().rev());
                }
            }
            flat
        })
        .collect::<Vec<_>>();
    for (node, children) in nodes.iter_mut().zip(children) {
        if children == inner(node) {
            continue;
        }
        if children.is_empty() {
            // Its rows are drawn beside it: no empty list is left there.
            node.list = None;
        } else if let Some(list) = &mut node.list {
            list.other_rows(children.len());
        } else if matches!(node.kind, Kind::Row | Kind::HoverCard) {
            // Side by side they would run out of the region.
            node.kind = Kind::Column;
        }
        node.children = children;
    }
}

/// How each node is drawn if it lies too deep. `order` has every parent
/// before its children.
fn parts(nodes: &[SceneNode], order: &[usize]) -> Vec<Deep> {
    // Whether a box that takes a tap is in the node.
    let mut around = vec![false; nodes.len()];
    let mut parts = vec![Deep::Shown; nodes.len()];
    for &index in order.iter().rev() {
        let node = &nodes[index];
        let mut inside = inner(node).iter();
        around[index] = inside.any(|&child| {
            nodes.get(child).is_some_and(takes_tap) || around.get(child) == Some(&true)
        });
        parts[index] = if takes_tap(node) && !around[index] {
            Deep::Line
        } else if inner(node).is_empty() || shows_itself(node) {
            Deep::Shown
        } else {
            Deep::Opened
        };
    }
    parts
}

/// A box with a callback around something, unlike a button with its text. A
/// hover card is no box: its trigger is drawn in its place.
fn takes_tap(node: &SceneNode) -> bool {
    !inner(node).is_empty()
        && node.kind != Kind::HoverCard
        && (node.click.is_some() || node.takes_keys())
}

/// Whether there is more to the node than the box around what is in it.
fn shows_itself(node: &SceneNode) -> bool {
    let picture = matches!(node.kind, Kind::Image | Kind::Svg | Kind::Path);
    let words = node.text.is_some() || node.view.is_some() || node.field.is_some();
    node.kind != Kind::HoverCard && (picture || words)
}

/// The deepest level each node is at, 0 for the root, and the nodes in an
/// order with every parent before its children. A node can have more than one
/// parent, so its level is known only when all of them have theirs.
fn levels(nodes: &[SceneNode], root: usize) -> (Vec<usize>, Vec<usize>) {
    let mut parents = vec![0_usize; nodes.len()];
    for &child in nodes.iter().flat_map(inner) {
        if let Some(count) = parents.get_mut(child) {
            *count += 1;
        }
    }
    let mut levels = vec![0; nodes.len()];
    let mut order = Vec::with_capacity(nodes.len());
    let mut ready = (0..nodes.len())
        .filter(|index| parents[*index] == 0)
        .collect::<Vec<_>>();
    while let Some(index) = ready.pop() {
        order.push(index);
        // A node that is not in the view gives its children no level.
        // A list has a box for all rows and one for each.
        let step = if nodes[index].list.is_some() { 3 } else { 1 };
        let next = if index == root || levels[index] > 0 {
            levels[index] + step
        } else {
            0
        };
        for &child in inner(&nodes[index]) {
            if let Some(level) = levels.get_mut(child) {
                *level = (*level).max(next);
                parents[child] -= 1;
                if parents[child] == 0 {
                    ready.push(child);
                }
            }
        }
    }
    (levels, order)
}
