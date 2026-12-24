//! The tree of a saved iPad-only tab, as it moves into the document.
use super::id;
use crate::core::pane_tree::Node;

/// A saved tab's tree with the document's new ids: the panes' ids for its
/// leaves, new container ids, and the tab's id for its root (Design G).
pub(super) fn migrated_tree(
    tree: &Node,
    tab_id: &str,
    panes: &[(String, String)],
) -> crate::Result<Node> {
    let mut tree = tree.clone();
    let mut pending = vec![&mut tree];
    while let Some(node) = pending.pop() {
        match node {
            Node::Terminal { id: leaf, terminal } => {
                if let Some((pane, _)) = panes.iter().find(|(_, t)| t == terminal) {
                    leaf.clone_from(pane);
                }
            }
            Node::Split {
                id: split,
                children,
                ..
            } => {
                *split = id("s")?;
                pending.extend(children.iter_mut().map(|child| &mut child.node));
            }
        }
    }
    if let Node::Split { id: root, .. } = &mut tree {
        *root = tab_id.to_owned();
    }
    Ok(tree)
}
