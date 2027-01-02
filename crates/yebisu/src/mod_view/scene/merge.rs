//! Many coloured pieces of one line as one text. A diff sends 10 to 30 text
//! nodes per line; drawing an element for each makes scrolling slow.
use super::{Kind, Look, SceneNode, Style};
use yebisu_mod_wire::limits::STRINGS_BYTES;

/// A coloured part of a merged text. Colours are 0xRRGGBBAA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// In UTF-8 bytes.
    pub(crate) len: usize,
    pub(crate) color: Option<u32>,
    pub(crate) background: Option<u32>,
}

/// Makes one text of each group of neighbouring plain texts in a row. A row
/// of nothing else takes the text itself; elsewhere the text is a new node
/// after the wire's, so every index a callback names stays the same. Nodes
/// can have several parents, so the merged ones are left as they were.
pub(super) fn texts(nodes: &mut Vec<SceneNode>) {
    // Shared nodes could multiply the text; what is over this stays apart.
    let mut budget = STRINGS_BYTES;
    for index in 0..nodes.len() {
        let Some(row) = nodes.get(index) else {
            return;
        };
        if row.kind != Kind::Row || row.style.gap > 0.0 || row.children.len() < 2 {
            continue;
        }
        let whole = row.text.is_none();
        let children = row.children.clone();
        let count = children.len();
        let mut kept = Vec::with_capacity(count);
        let mut rest = children.as_slice();
        while let Some(&child) = rest.first() {
            let group = plain_prefix(nodes, rest);
            let Some((text, runs)) = joined(nodes, rest.get(..group), &mut budget) else {
                let alone = group.max(1);
                kept.extend(rest.iter().take(alone));
                rest = rest.get(alone..).unwrap_or_default();
                continue;
            };
            rest = rest.get(group..).unwrap_or_default();
            if whole && group == count {
                if let Some(row) = nodes.get_mut(index) {
                    row.text = Some(text);
                    row.runs = runs;
                }
            } else {
                kept.push(nodes.len());
                if let Some(first) = nodes.get(child).cloned() {
                    nodes.push(SceneNode {
                        text: Some(text),
                        runs,
                        style: Style::default(),
                        ..first
                    });
                }
            }
        }
        if let Some(row) = nodes.get_mut(index) {
            row.children = kept;
        }
    }
}

fn plain_prefix(nodes: &[SceneNode], children: &[usize]) -> usize {
    let plain = |&&child: &&usize| nodes.get(child).is_some_and(is_plain);
    children.iter().take_while(plain).count()
}

/// Whether the node is only coloured text on one line.
fn is_plain(node: &SceneNode) -> bool {
    let only_colours = Style {
        color: node.style.color,
        background: node.style.background,
        ..Style::default()
    };
    node.kind == Kind::Text
        && node.click.is_none()
        && node.key.is_none()
        && node.hover.is_none()
        && node.size.is_none()
        && node.layout.is_none()
        && node.children.is_empty()
        && node.loops.is_empty()
        && node.view.is_none()
        && node.look == Look::default()
        && node.style == only_colours
        && node.text.as_ref().is_some_and(|text| !text.contains('\n'))
}

fn joined(
    nodes: &[SceneNode],
    group: Option<&[usize]>,
    budget: &mut usize,
) -> Option<(String, Vec<Run>)> {
    let group = group.filter(|group| group.len() > 1)?;
    let parts = || group.iter().filter_map(|&child| nodes.get(child));
    let bytes = parts()
        .filter_map(|part| part.text.as_ref())
        .map(String::len);
    *budget = budget.checked_sub(bytes.sum())?;
    let mut text = String::new();
    let mut runs = Vec::with_capacity(group.len());
    for part in parts() {
        let words = part.text.as_deref().unwrap_or_default();
        text.push_str(words);
        runs.push(Run {
            len: words.len(),
            color: part.style.color,
            background: part.style.background,
        });
    }
    Some((text, runs))
}
