//! The terminal-only part of `herdr-app`'s pane trees (N panes).
//!
//! A tab whose tree holds only terminal blocks in rows and columns, at any
//! depth, with any number of children and `weight` or `px` sizes, is drawn
//! as that tree (`project`). Anything else (a stack, a mod or agent block, a
//! floating block, a type newer than this build) is drawn one terminal at a
//! time and never changed from the iPad: the document keeps it as it is.
//!
//! The layout intents here change one container of the latest document in
//! place (Design C): its children's sizes, or its direction. Every other
//! key of the container and of the rest of the document stays.
use super::herdr_doc::DocError;
use super::pane_tree::{Axis, Child, Extent, Node};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The titles that the blocks of a tab were given, by terminal. A block may
/// be anywhere in the tree, also below what yebisu cannot draw.
pub(crate) fn pane_names(root: &Value) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    // The document's parser bounds the depth (128), so this list is short.
    let mut nodes = vec![root];
    while let Some(node) = nodes.pop() {
        let terminal = node.pointer("/content/terminal").and_then(Value::as_str);
        let title = node.get("title").and_then(Value::as_str);
        if let (Some(terminal), Some(title)) = (terminal, title) {
            names.insert(terminal.to_owned(), title.to_owned());
        }
        for key in ["children", "floating"] {
            nodes.extend(
                node.get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten(),
            );
        }
    }
    names
}

/// The deepest tree yebisu splits further in the document. Each container
/// nests the JSON two levels, and the readers of the document (herdr-core's
/// clients, the official app, yebisu) refuse JSON nested past 128 levels, so
/// a split that wraps a pane any deeper would make the whole document
/// unreadable. This bounds depth only: any number of panes still fit.
pub(crate) const MAX_DEPTH: usize = 40;

/// `Err` when splitting `terminal` along `axis` would wrap it in a container
/// past `MAX_DEPTH`. A split along the target's own row or column joins it
/// and nests nothing, so it is never refused for depth.
pub(crate) fn depth_left(tree: Option<&Node>, terminal: &str, axis: Axis) -> Result<(), DocError> {
    let Some(tree) = tree else {
        return Ok(());
    };
    if tree.parent_axis(terminal) == Some(axis) {
        return Ok(());
    }
    match tree.path_of(terminal) {
        Some(path) if path.len() >= MAX_DEPTH => Err(DocError::TooDeep),
        _ => Ok(()),
    }
}

/// The tab tree yebisu draws, or `None` when it holds anything but
/// terminal blocks in rows and columns. A container with one child is that
/// child (the official app's new tab is a row of one block).
pub(crate) fn project(root: &Value) -> Option<Node> {
    if root.get("floating").is_some_and(|f| !f.is_null()) {
        return None;
    }
    let id = root.get("id").and_then(Value::as_str).unwrap_or_default();
    match root.get("type").and_then(Value::as_str)? {
        "block" => {
            let terminal = root.get("content")?.get("terminal")?.as_str()?;
            Some(Node::Terminal {
                id: if id.is_empty() {
                    format!("doc-{terminal}")
                } else {
                    id.to_owned()
                },
                terminal: terminal.to_owned(),
            })
        }
        kind @ ("row" | "column") => {
            let children = root
                .get("children")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut nodes = Vec::with_capacity(children.len());
            for child in children {
                nodes.push(Child {
                    extent: extent(child),
                    node: project(child)?,
                });
            }
            match nodes.len() {
                0 => None,
                1 => nodes.pop().map(|child| child.node),
                _ => Some(Node::Split {
                    id: if id.is_empty() {
                        format!("doc-{kind}-{}", nodes.len())
                    } else {
                        id.to_owned()
                    },
                    axis: if kind == "row" {
                        Axis::Row
                    } else {
                        Axis::Column
                    },
                    children: nodes,
                }),
            }
        }
        _ => None,
    }
}

/// `tree` as `herdr-app` nodes: terminal blocks in rows and columns, each
/// child with its `size`. Used once, to move a saved tab in (Design G).
pub(crate) fn document_tree(tree: &Node) -> Value {
    match tree {
        Node::Terminal { id, terminal } => {
            json!({"id": id, "type": "block", "content": {"terminal": terminal}})
        }
        Node::Split { id, axis, children } => json!({
            "id": id, "type": axis.as_str(),
            "children": children.iter().map(|child| {
                let mut node = document_tree(&child.node);
                node["size"] = match child.extent {
                    Extent::Weight(weight) => json!({"weight": weight}),
                    Extent::Pixels(px) => json!({"px": px}),
                };
                node
            }).collect::<Vec<_>>(),
        }),
    }
}

/// A child's `size`: `weight`, else `px`; anything else is an equal share.
fn extent(node: &Value) -> Extent {
    let size = node.get("size");
    let read = |key| {
        size.and_then(|size| size.get(key))
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite() && *value > 0.0)
    };
    match (read("weight"), read("px")) {
        (Some(weight), _) => Extent::Weight(weight),
        (None, Some(px)) => Extent::Pixels(px),
        (None, None) => Extent::Weight(1.0),
    }
}

/// The container `id` under `node`, with its tab root found by the caller.
fn container_mut<'a>(node: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    if node.get("id").and_then(Value::as_str) == Some(id)
        && matches!(
            node.get("type").and_then(Value::as_str),
            Some("row" | "column")
        )
    {
        return Some(node);
    }
    node.get_mut("children")?
        .as_array_mut()?
        .iter_mut()
        .find_map(|child| container_mut(child, id))
}

/// Whether container `id` is somewhere in `node`.
pub(crate) fn holds_container(node: &Value, id: &str) -> bool {
    node.get("id").and_then(Value::as_str) == Some(id)
        || node
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|children| children.iter().any(|c| holds_container(c, id)))
}

/// Sets each child's `weight` of container `id` (Resize). The number of
/// weights must be its number of children; a `px` child becomes a weight.
/// False (nothing changed) when the sizes are already these.
pub(crate) fn set_weights(root: &mut Value, id: &str, weights: &[f64]) -> Result<bool, DocError> {
    let container = container_mut(root, id).ok_or(DocError::Missing("container"))?;
    let Some(Value::Array(children)) = container.get_mut("children") else {
        return Err(DocError::Missing("container"));
    };
    if children.len() != weights.len() {
        return Err(DocError::Undrawable);
    }
    let mut changed = false;
    for (child, weight) in children.iter_mut().zip(weights) {
        let number = serde_json::Number::from_f64(*weight).ok_or(DocError::Undrawable)?;
        let now = child
            .get("size")
            .and_then(|size| size.get("weight"))
            .and_then(Value::as_f64);
        if now == Some(*weight) && child.get("size").and_then(|s| s.get("px")).is_none() {
            continue;
        }
        let object = child.as_object_mut().ok_or(DocError::Undrawable)?;
        let size = object.entry("size").or_insert_with(|| json!({}));
        if let Value::Object(size) = size {
            size.shift_remove("px");
            size.insert("weight".into(), Value::Number(number));
        } else {
            *size = json!({"weight": number});
        }
        changed = true;
    }
    Ok(changed)
}

/// Turns container `id` into a row or a column (Toggle split direction).
/// False when it already runs that way.
pub(crate) fn set_axis(root: &mut Value, id: &str, axis: Axis) -> Result<bool, DocError> {
    let container = container_mut(root, id).ok_or(DocError::Missing("container"))?;
    if container.get("type").and_then(Value::as_str) == Some(axis.as_str()) {
        return Ok(false);
    }
    container["type"] = json!(axis.as_str());
    Ok(true)
}

#[cfg(test)]
#[path = "herdr_doc_tree_tests.rs"]
mod tests;
