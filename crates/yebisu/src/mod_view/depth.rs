//! How deep a view is drawn. GPUI lays out and paints an element inside its
//! parent's call, so every level takes stack, and the main thread of an iPad
//! app has 1 MiB. The wire accepts 256 levels, which take about 6 MiB in a
//! test build: the app would end with the view on the screen (issue 2154).
use super::scene::SceneNode;

/// The levels of boxes drawn in each other.
pub(super) const LEVELS: usize = 48;

/// Makes `nodes`, a tree from `root` without a cycle, at most [`LEVELS`] deep
/// and keeps every node: what lies deeper is drawn in the last box that fits,
/// one after the other in reading order. A node keeps its index, which names
/// it in the events for the runner.
pub(super) fn flatten(nodes: &mut [SceneNode], root: usize) {
    let levels = levels(nodes, root);
    let deep = |index: usize| levels.get(index).is_some_and(|level| *level >= LEVELS);
    if !(0..nodes.len()).any(deep) {
        return;
    }
    let children = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            if deep(index) {
                return Vec::new();
            }
            let mut flat = Vec::with_capacity(node.children.len());
            let mut next = node.children.iter().rev().copied().collect::<Vec<_>>();
            while let Some(child) = next.pop() {
                flat.push(child);
                if deep(child)
                    && let Some(child) = nodes.get(child)
                {
                    next.extend(child.children.iter().rev());
                }
            }
            flat
        })
        .collect::<Vec<_>>();
    for (node, children) in nodes.iter_mut().zip(children) {
        if children == node.children {
            continue;
        }
        if children.is_empty() {
            // Its rows are drawn beside it: no empty list is left there.
            node.list = None;
        } else if let Some(list) = &mut node.list {
            list.forget_heights();
        }
        node.children = children;
    }
}

/// The deepest level each node is at, 0 for the root. A node can have more
/// than one parent, so its level is known only when all of them have theirs.
fn levels(nodes: &[SceneNode], root: usize) -> Vec<usize> {
    let mut parents = vec![0_usize; nodes.len()];
    let children = nodes.iter().flat_map(|node| &node.children);
    for &child in children {
        if let Some(count) = parents.get_mut(child) {
            *count += 1;
        }
    }
    let mut levels = vec![0; nodes.len()];
    let mut ready = (0..nodes.len())
        .filter(|index| parents[*index] == 0)
        .collect::<Vec<_>>();
    while let Some(index) = ready.pop() {
        // A node that is not in the view gives its children no level.
        // A list puts each row in a box of its own.
        let step = 1 + usize::from(nodes[index].list.is_some());
        let next = if index == root || levels[index] > 0 {
            levels[index] + step
        } else {
            0
        };
        for &child in &nodes[index].children {
            if let Some(level) = levels.get_mut(child) {
                *level = (*level).max(next);
                parents[child] -= 1;
                if parents[child] == 0 {
                    ready.push(child);
                }
            }
        }
    }
    levels
}
